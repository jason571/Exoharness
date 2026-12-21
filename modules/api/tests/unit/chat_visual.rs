// SPDX-License-Identifier: AGPL-3.0-only
use super::*;
use exoharness_artifacts::Artifacts;
use exoharness_tools::ToolRuntime;

const BASE: &str = "https://media.example.test";
pub(super) async fn tools(
    root: &tempfile::TempDir,
    store: PostgresStore,
    runtime: Arc<ModelRuntime>,
) -> Arc<ToolRuntime> {
    let root = root.path().to_owned();
    tokio::task::spawn_blocking(move || {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let namespace = format!(
            "pro_vis_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let r = PostgresStore::connect(
            &std::env::var("EXOHARNESS_PRO_TEST_DATABASE_URL").unwrap(),
            &namespace,
        )
        .unwrap();
        r.migrate_registry().unwrap();
        let registry = Arc::new(exoharness_registry::Registry(r));
        let skills = Arc::new(
            exoharness_skills::Skills::open(root.join("skills"), registry.clone()).unwrap(),
        );
        let secrets =
            Arc::new(exoharness_secrets::SecretStore::open(root.join("secrets")).unwrap());
        let mcp = Arc::new(exoharness_mcp::Mcp::new(registry.clone(), secrets));
        let artifacts =
            Arc::new(Artifacts::open(root.join("artifacts"), store.clone(), BASE).unwrap());
        Arc::new(ToolRuntime {
            identity: None,
            execution: store,
            registry,
            skills,
            mcp,
            artifacts,
            model_runtime: Some(runtime),
            sandbox: None,
        })
    })
    .await
    .unwrap()
}

async fn upload(
    f: &Fixture,
    path: &str,
    token: &str,
    parts: &[(usize, &[u8])],
) -> (StatusCode, Value) {
    let meta = json!({"prompt":"Describe the image and video.","attachments":[{"type":"image","name":"one.png"},{"type":"video","name":"clip.mp4"}]});
    form_request(f, path, token, parts, meta).await
}

async fn form_request(
    f: &Fixture,
    path: &str,
    token: &str,
    parts: &[(usize, &[u8])],
    meta: Value,
) -> (StatusCode, Value) {
    let mut buf =
        format!("--visual\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\r\n{meta}\r\n")
            .into_bytes();
    for (i, data) in parts {
        buf.extend_from_slice(format!("--visual\r\nContent-Disposition: form-data; name=\"file_{i}\"; filename=\"blob\"\r\n\r\n").as_bytes());
        buf.extend_from_slice(data);
        buf.extend_from_slice(b"\r\n");
    }
    buf.extend_from_slice(b"--visual--\r\n");
    let response = f
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("host", "127.0.0.1:9798")
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "multipart/form-data; boundary=visual")
                .body(Body::from(buf))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or_default())
}

#[tokio::test]
async fn multipart_uses_expiring_owned_media_and_does_not_replay_or_log_urls() {
    let upstream = server::Server::new(server::Reply::json(server::answer())).await;
    let f = fixture_with_uploads(&upstream.url, true).await;
    let mut model = f.models.catalog()["models"][0].clone();
    model["thinking"] = json!("medium");
    model["image_input"] = json!("yes");
    assert!(f.models.save_model(model.clone(), None).is_err());
    model["image_input"] = json!(true);
    model["video_input"] = json!(true);
    f.models.save_model(model.clone(), None).unwrap();
    let sid = request(&f, USER, "POST", "/v1/sessions", json!({"title":null}))
        .await
        .1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/v1/sessions/{sid}/turns");
    let png = b"\x89PNG\r\n\x1a\nimage";
    let mut clip = b"\x00\x00\x00\x18ftypisom".to_vec();
    clip.resize(2 * 1024 * 1024 + 1, 0x51);
    for parts in [
        vec![(0, &b"wrong"[..]), (1, &clip[..])],
        vec![(0, png), (0, png)],
        vec![(0, png)],
        vec![(0, png), (1, png)],
    ] {
        assert_eq!(
            upload(&f, &path, USER, &parts).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        upload(
            &f,
            &path,
            USER,
            &[(0, &vec![1; 5 * 1024 * 1024 + 1]), (1, &clip)]
        )
        .await
        .0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let parts = [(1, &clip[..]), (0, &png[..])];
    assert!(upload(&f, &path, OTHER, &parts).await.0.is_client_error());
    assert!(upstream.state.received.lock().unwrap().is_empty());
    let (status, started) = upload(&f, &path, USER, &parts).await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let run = started["run_id"].as_str().unwrap().to_owned();
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    let body = upstream.state.received.lock().unwrap()[0].1.clone();
    assert_eq!(body["stream"], true);
    assert_eq!(body["reasoning_effort"], "medium");
    let arrays: Vec<_> = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_array())
        .collect();
    assert_eq!(arrays.len(), 1);
    let content = arrays[0].clone();
    assert_eq!(content.len(), 3);
    assert_eq!(content[0]["type"], "text");
    let text = content[0]["text"].as_str().unwrap();
    assert!(text.contains("Describe the image") && !text.contains("signature="));
    let root = f._root.path().join("artifacts");
    let store = f.store.clone();
    let ids = tokio::task::spawn_blocking(move || {
        let art = Artifacts::open(root, store.clone(), BASE).unwrap();
        let mut ids = vec![];
        for (item, (key, name, size)) in content[1..].iter().zip([
            ("image_url", "one.png", png.len()),
            ("video_url", "clip.mp4", clip.len()),
        ]) {
            assert_eq!(item["type"], key);
            let url = url::Url::parse(item[key]["url"].as_str().unwrap()).unwrap();
            assert_eq!(url.origin().ascii_serialization(), BASE);
            let id = url.path_segments().unwrap().nth(1).unwrap();
            let q: std::collections::HashMap<_, _> = url.query_pairs().collect();
            let expiry = q["expires"].parse::<u64>().unwrap();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs();
            assert!((now + 800..=now + 901).contains(&expiry));
            assert_eq!(
                art.open_signed(id, name, expiry, &q["signature"])
                    .unwrap()
                    .0
                    .size_bytes,
                size as i64
            );
            assert!(art.open_signed(id, name, 0, &q["signature"]).is_err());
            let expired = url::Url::parse(&art.url(id, name, now - 1, false).unwrap()).unwrap();
            let sig = expired
                .query_pairs()
                .find(|(k, _)| k == "signature")
                .unwrap()
                .1;
            assert!(art.open_signed(id, name, now - 1, &sig).is_err());
            assert!(art.open_owned("other", id).is_err());
            ids.push(id.to_owned());
        }
        let trace = store.trace_request(&run, "chat-model-1", 1, None).unwrap();
        let mut evidence = String::new();
        for part in trace["manifest"]["parts"].as_array().unwrap() {
            let data = store
                .trace_request(&run, "chat-model-1", 1, part["sha256"].as_str())
                .unwrap();
            evidence.push_str(&data.to_string());
        }
        assert!(
            !evidence.contains("signature=")
                && !evidence.contains("base64,")
                && evidence.contains("signed_url")
        );
        ids
    })
    .await
    .unwrap();
    let follow = request(
        &f,
        USER,
        "POST",
        &path,
        json!({"prompt":"Summarize again."}),
    )
    .await
    .1;
    assert_eq!(
        terminal(&f, follow["run_id"].as_str().unwrap()).await,
        RunState::Succeeded
    );
    let next = upstream.state.received.lock().unwrap()[1].1.to_string();
    assert!(ids.iter().all(|id| next.contains(id)));
    assert!(
        !next.contains("signature=") && !next.contains("video_url") && !next.contains("image_url")
    );
    model["image_input"] = json!(false);
    model["video_input"] = json!(false);
    f.models.save_model(model, None).unwrap();
    let legacy=request(&f,USER,"POST",&path,json!({"prompt":"Store this.","attachments":[{"type":"image","name":"old.png","data":"iVBORw0KGgo="}]})).await.1;
    assert_eq!(
        terminal(&f, legacy["run_id"].as_str().unwrap()).await,
        RunState::Succeeded
    );
    let old = upstream.state.received.lock().unwrap()[2].1.to_string();
    assert!(
        old.contains("old.png")
            && !old.contains("signature=")
            && !old.contains("image_url")
            && !old.contains("iVBORw0KGgo")
    );
    f.tasks.close().await;
}

#[tokio::test]
async fn direct_images_and_signed_video_share_one_stream_without_replay() {
    use axum::{
        extract::{DefaultBodyLimit, FromRequest, Multipart, State},
        routing::post,
    };
    use tokio::sync::mpsc;
    type Capture = (Value, Vec<(String, String, String, Vec<u8>)>);
    async fn receive(
        State(sender): State<mpsc::Sender<Capture>>,
        request: axum::extract::Request,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        let headers = request.headers();
        assert_eq!(headers["accept"], "text/event-stream");
        assert!(headers.contains_key("authorization"));
        let is_form = headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("multipart/form-data; boundary=");
        let mut parts = Vec::new();
        let body: Value = if is_form {
            let mut form = Multipart::from_request(request, &()).await.unwrap();
            let payload = form.next_field().await.unwrap().unwrap();
            assert_eq!(payload.name(), Some("request"));
            let payload = serde_json::from_slice(&payload.bytes().await.unwrap()).unwrap();
            while let Some(part) = form.next_field().await.unwrap() {
                parts.push((
                    part.name().unwrap().to_owned(),
                    part.file_name().unwrap().to_owned(),
                    part.content_type().unwrap().to_owned(),
                    part.bytes().await.unwrap().to_vec(),
                ));
            }
            payload
        } else {
            assert_eq!(headers["content-type"], "application/json");
            axum::Json::<Value>::from_request(request, &())
                .await
                .unwrap()
                .0
        };
        let rejected = body.to_string().contains("reject_this_upload");
        sender.send((body, parts)).await.unwrap();
        if rejected {
            return (
                StatusCode::BAD_REQUEST,
                axum::Json(json!({"error":{"message":"invalid image"}})),
            )
                .into_response();
        }
        let chunk = json!({"id":"stream-1","choices":[{"index":0,"delta":{"content":"OK"},"finish_reason":null}]});
        let finish =
            json!({"id":"stream-1","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]});
        let usage = json!({"choices":[],"usage":{"prompt_tokens":40,"completion_tokens":1}});
        (
            [("content-type", "text/event-stream")],
            format!("data: {chunk}\n\ndata: {finish}\n\ndata: {usage}\n\ndata: [DONE]\n\n"),
        )
            .into_response()
    }
    let (tx, mut rx) = mpsc::channel(8);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let app = Router::new()
        .route("/v1/chat/completions", post(receive))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .with_state(tx);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let f = fixture_with_uploads(&base, true).await;
    let mut m = f.models.catalog()["models"][0].clone();
    m["image_input"] = json!(true);
    m["video_input"] = json!(true);
    m["thinking"] = json!("medium");
    for value in [json!("path"), json!(false), Value::Null] {
        m["image_transport"] = value;
        assert!(f.models.save_model(m.clone(), None).is_err());
    }
    m["image_transport"] = json!("multipart");
    f.models.save_model(m, None).unwrap();
    let sid = request(&f, USER, "POST", "/v1/sessions", json!({"title":null}))
        .await
        .1["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/v1/sessions/{sid}/turns");
    let mut png = b"\x89PNG\r\n\x1a\nprivate-pixels".to_vec();
    png.resize(2 * 1024 * 1024 + 55, 0xfe);
    let clip = b"\x00\x00\x00\x18ftypisom";
    let jpeg = b"\xff\xd8\xffanother-image";
    let meta = json!({"prompt":"Describe the media.","attachments":[{"type":"image","name":"原图.png"},{"type":"video","name":"clip.mp4"},{"type":"image","name":"two.jpeg"}]});
    let (status, started) =
        form_request(&f, &path, USER, &[(2, jpeg), (1, clip), (0, &png)], meta).await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let run = started["run_id"].as_str().unwrap().to_owned();
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    let (body, parts) = rx.try_recv().unwrap();
    assert_eq!(parts.len(), 2);
    assert_eq!(
        parts[0],
        (
            "file_0".into(),
            "file_0.png".into(),
            "image/png".into(),
            png
        )
    );
    assert_eq!(
        parts[1],
        (
            "file_1".into(),
            "file_1.jpg".into(),
            "image/jpeg".into(),
            jpeg.to_vec()
        )
    );
    assert_eq!(body["stream"], true);
    assert_eq!(body["reasoning_effort"], "medium");
    assert_eq!(body["stream_options"]["include_usage"], true);
    let messages = body["messages"].as_array().unwrap();
    let parts = messages
        .iter()
        .find_map(|m| m["content"].as_array())
        .unwrap();
    assert_eq!(parts[1]["image_url"]["url"], "attachment://file_0");
    assert!(
        parts[2]["video_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with(BASE)
    );
    assert_eq!(parts[3]["image_url"]["url"], "attachment://file_1");
    assert_eq!(body.to_string().matches("signature=").count(), 1);
    let store = f.store.clone();
    tokio::task::spawn_blocking(move || {
        let trace = store.trace_request(&run, "chat-model-1", 1, None).unwrap();
        let mut evidence = String::new();
        for part in trace["manifest"]["parts"].as_array().unwrap() {
            evidence.push_str(
                &store
                    .trace_request(&run, "chat-model-1", 1, part["sha256"].as_str())
                    .unwrap()
                    .to_string(),
            );
        }
        for term in ["multipart", "mixed", "signed_url"] {
            assert!(evidence.contains(term));
        }
        for term in [
            "attachment://",
            "private-pixels",
            "signature=",
            "data:image",
        ] {
            assert!(!evidence.contains(term));
        }
    })
    .await
    .unwrap();
    let follow = request(&f, USER, "POST", &path, json!({"prompt":"Summarize."}))
        .await
        .1;
    assert_eq!(
        terminal(&f, follow["run_id"].as_str().unwrap()).await,
        RunState::Succeeded
    );
    let (plain, parts) = rx.try_recv().unwrap();
    assert!(parts.is_empty() && !plain.to_string().contains("attachment://"));
    let reject =
        json!({"prompt":"reject_this_upload","attachments":[{"type":"image","name":"two.jpeg"}]});
    let (status, denied) = form_request(&f, &path, USER, &[(0, jpeg)], reject).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_ne!(
        terminal(&f, denied["run_id"].as_str().unwrap()).await,
        RunState::Succeeded
    );
    let (body, sent) = rx.try_recv().unwrap();
    assert_eq!(sent.len(), 1);
    assert!(!body.to_string().contains("signature="));
    assert!(rx.try_recv().is_err());
    f.tasks.close().await;
    task.abort();
}

use super::*;
use axum::{Json, http::HeaderMap, routing::post};
use exoharness_configuration::embedding::{Device, Provider};
use exoharness_model_runtime::ModelRuntime;
const ADMIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const PATH: &str = "/v1/embedding-configuration";

#[tokio::test]
async fn remote_batch_restart_redaction_and_failure_isolation() {
    let (dir, models, router) = fixture_with_adapter(true).await;
    let (status, _) = request(
        &router,
        "GET",
        PATH,
        Value::Null,
        "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, current) = request(&router, "GET", PATH, Value::Null, ADMIN).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(current["provider"]["device"], "cpu");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = calls.clone();
    let service=Router::new().route("/v1/embeddings",post(move|headers:HeaderMap,Json(body):Json<Value>|async move{
        counter.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        assert_eq!(headers["authorization"],"Bearer private-embedding-test");
        assert_eq!(body["encoding_format"],"float");
        let size=if body["model"]=="wrong"{512}else{1024};
        let mut data=Vec::new();
        for i in 0..body["input"].as_array().unwrap().len(){
            let mut embedding=vec![0.;size];
            embedding[i]=2.;
            data.push(json!({"index":if body["model"]=="duplicate"{0}else{i},"embedding":embedding}));
        }
        data.reverse();
        Json(json!({"data":data}))
    })).route("/other/embeddings",post(|headers:HeaderMap|async move{
        assert!(!headers.contains_key("authorization"));
        StatusCode::UNAUTHORIZED
    }));
    let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let mut body = json!({"expected_revision":0,"provider":{"mode":"api","endpoint":format!("{url}/v1/embeddings"),"model":"bge"},"api_key":"private-embedding-test"});
    let (s, test) = request(
        &router,
        "POST",
        &format!("{PATH}/test"),
        body.clone(),
        ADMIN,
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{test}");
    assert_eq!(test["revision"], 0);
    let (s, saved) = request(&router, "PUT", PATH, body.clone(), ADMIN).await;
    assert_eq!(s, StatusCode::OK, "{saved}");
    assert_eq!(saved["api_key_configured"], true);
    assert_eq!(saved["ready"], true);
    assert!(!saved.to_string().contains("private-embedding-test"));
    assert_eq!(
        request(&router, "PUT", PATH, body.clone(), ADMIN).await.0,
        StatusCode::CONFLICT
    );
    body["expected_revision"] = json!(1);
    body.as_object_mut().unwrap().remove("api_key");
    for (model, code) in [
        ("wrong", "embedding_dimensions"),
        ("duplicate", "embedding_response"),
    ] {
        body["provider"]["model"] = json!(model);
        let (s, res) = request(&router, "PUT", PATH, body.clone(), ADMIN).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(res["error"]["code"], code);
    }
    body["provider"]["endpoint"] = json!(format!("{url}/other/embeddings"));
    assert_eq!(
        request(&router, "PUT", PATH, body, ADMIN).await.1["error"]["code"],
        "embedding_auth"
    );
    assert_eq!(models.revision(), 0);
    let m = Arc::new(Models::open(dir.path()).unwrap());
    let rt = ModelRuntime::new(m, Default::default()).unwrap();
    let encoder = rt.history_provider().await.unwrap();
    let vectors = encoder
        .encode(vec!["one".into(), "two".into(), "three".into()])
        .await
        .unwrap();
    assert_eq!(vectors[0][0], 1.);
    assert_eq!(vectors[2][2], 1.);
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 5);
    assert_eq!(rt.history_configuration().await.unwrap()["revision"], 1);
    assert!(
        !std::fs::read_to_string(dir.path().join("embedding-current.json"))
            .unwrap()
            .contains("private-embedding-test")
    );
    server.abort();
}

#[tokio::test]
#[ignore = "requires CUDA ONNX Runtime and local BGE"]
async fn switch_local_cpu_cuda_cpu_and_reload() {
    let (dir, models, router) = fixture_with_adapter(true).await;
    let directory = std::env::var("EXOHARNESS_HISTORY_MODEL").unwrap();
    let mut revision = 0;
    for device in ["cpu", "gpu", "cpu"] {
        let body = json!({"expected_revision":revision,"provider":{"mode":"local","directory":directory,"device":device,"gpu_id":0}});
        let (s, saved) = request(&router, "PUT", PATH, body, ADMIN).await;
        assert_eq!(s, StatusCode::OK, "{saved}");
        revision += 1;
        assert_eq!(saved["provider"]["device"], device);
        assert_eq!(saved["dimensions"], 1024);
        assert_eq!(saved["revision"], revision);
        eprintln!("{} probe_ms={}", device, saved["probe_ms"]);
        assert_eq!(models.history_binding().unwrap().revision, revision);
    }
    let mut bad = json!({"expected_revision":3,"provider":{"mode":"local","device":"cpu","directory":"/no/such/encoder"}});
    assert_eq!(
        request(&router, "PUT", PATH, bad.clone(), ADMIN).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    bad["provider"] = json!({"mode":"local","device":"gpu","directory":directory,"gpu_id":999});
    assert_eq!(
        request(&router, "PUT", PATH, bad, ADMIN).await.1["error"]["code"],
        "embedding_gpu"
    );
    let binding = Models::open(dir.path()).unwrap().history_binding().unwrap();
    assert_eq!(binding.revision, 3);
    assert!(matches!(
        binding.provider,
        Provider::Local {
            device: Device::Cpu,
            ..
        }
    ));
}

#[tokio::test]
async fn saved_api_key_survives_local_restarts_and_stays_bound_to_its_endpoint() {
    use exoharness_configuration::embedding::Binding;
    let (dir, models, _) = fixture_with_adapter(true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/v1/embeddings", listener.local_addr().unwrap());
    let api = Provider::Api {
        endpoint: endpoint.clone(),
        model: "bge".into(),
    };
    let service = Router::new().route(
        "/v1/embeddings",
        post(|headers: HeaderMap| async move {
            if let Some(auth) = headers.get("authorization") {
                assert_eq!(auth, "Bearer retained-test-key");
            }
            Json(json!({"data":[
                {"index":0,"embedding":vec![1.;1024]},
                {"index":1,"embedding":vec![2.;1024]}
            ]}))
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let runtime = Arc::new(ModelRuntime::new(models.clone(), Default::default()).unwrap());
    runtime
        .configure_history(
            api.clone(),
            Some("retained-test-key".into()),
            false,
            0,
            true,
        )
        .await
        .unwrap();
    let keys = dir.path().join("embedding-keys");
    let original = std::fs::read_dir(&keys)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    // Simulate a pre-upgrade pointer with no saved_api field.
    let raw = std::fs::read_to_string(dir.path().join("embedding-current.json")).unwrap();
    assert!(!raw.contains("saved_api"));
    assert!(!raw.contains("retained-test-key"));
    for (revision, device) in [(1, Device::Cpu), (2, Device::Gpu)] {
        let local = Provider::Local {
            directory: "/srv/bge".into(),
            device,
            gpu_id: 0,
        };
        models
            .persist_history_binding(&Binding {
                revision,
                provider: local,
                key: None,
            })
            .unwrap();
        assert!(original.is_file());
        let reopened = Models::open(dir.path()).unwrap();
        assert!(reopened.history_binding().unwrap().key.is_none());
        let settings = reopened.history_settings().unwrap();
        let other = Provider::Api {
            endpoint: format!("{endpoint}/other/embeddings"),
            model: "bge".into(),
        };
        assert!(
            reopened
                .history_api_key(&settings, &other)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            reopened
                .history_api_key(&settings, &api)
                .unwrap()
                .as_deref(),
            Some("retained-test-key")
        );
    }
    let reopened = Arc::new(Models::open(dir.path()).unwrap());
    let runtime = Arc::new(ModelRuntime::new(reopened.clone(), Default::default()).unwrap());
    let view = runtime.history_configuration().await.unwrap();
    assert_eq!(view["api_key_configured"], true);
    assert_eq!(view["saved_api"]["endpoint"], endpoint);
    assert!(!view.to_string().contains("retained-test-key"));
    runtime
        .configure_history(api.clone(), None, false, 3, true)
        .await
        .unwrap();
    assert_eq!(
        reopened.history_binding().unwrap().key.as_deref(),
        Some("retained-test-key")
    );
    let cleared = runtime
        .configure_history(api, None, true, 4, true)
        .await
        .unwrap();
    assert_eq!(cleared["api_key_configured"], false);
    assert_eq!(std::fs::read_dir(&keys).unwrap().count(), 0);
    server.abort();
}

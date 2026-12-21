use super::*;
use axum::response::Response;

async fn send(
    router: &Router,
    app: &Value,
    user: &str,
    body: Value,
    key: Option<&str>,
    after: Option<&str>,
) -> Response {
    let mut request = Request::builder()
        .method("POST")
        .uri("/v1/external/chat")
        .header("host", "127.0.0.1:9798")
        .header("content-type", "application/json")
        .header(
            "authorization",
            format!("Bearer {}", app["client_secret"].as_str().unwrap()),
        )
        .header(
            "x-exoharness-client-id",
            app["application"]["client_id"].as_str().unwrap(),
        )
        .header("x-exoharness-user-id", user);
    if let Some(key) = key {
        request = request.header("idempotency-key", key);
    }
    if let Some(after) = after {
        request = request.header("last-event-id", after);
    }
    router
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap()
}
async fn events(response: Response) -> Vec<(Option<u64>, Value)> {
    assert_eq!(response.status(), StatusCode::OK);
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );
    let bytes = tokio::time::timeout(Duration::from_secs(8), response.into_body().collect())
        .await
        .unwrap()
        .unwrap()
        .to_bytes();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    text.split("\n\n")
        .filter_map(|chunk| {
            let mut id = None;
            let mut data = None;
            for line in chunk.lines() {
                if let Some(value) = line.strip_prefix("id:") {
                    id = Some(value.trim().parse().unwrap());
                }
                if let Some(value) = line.strip_prefix("data:") {
                    data = Some(serde_json::from_str(value.trim()).unwrap());
                }
            }
            data.map(|data| (id, data))
        })
        .collect()
}
fn complete(events: &[(Option<u64>, Value)]) -> &Value {
    let response = &events
        .iter()
        .find(|(_, event)| event["type"] == "complete")
        .unwrap()
        .1["response"];
    assert_eq!(response["answer"], "OK");
    assert!(response["artifacts"].is_array());
    response
}

#[tokio::test]
async fn failed_and_cancelled_runs_replay_terminal_events_without_retrying() {
    let f = support::fixture().await;
    let mut reply =
        server::Reply::json(json!({"error":{"message":"fixture authentication failure"}}));
    reply.status = StatusCode::UNAUTHORIZED;
    let upstream = server::Server::new(reply).await;
    let (router, tasks, _stop) = external(&f, &upstream).await;
    let app = create_direct_app(&f, "terminal_stream", false).await;
    let body = json!({"prompt":"A failed request"});
    let failed =
        events(send(&router, &app, "caller", body.clone(), Some("failure"), None).await).await;
    assert!(failed.iter().any(|(_, event)| event["type"] == "failed"));
    let count = upstream.count();
    assert!(count > 0);
    let replay = events(send(&router, &app, "caller", body, Some("failure"), None).await).await;
    assert!(replay.iter().any(|(_, event)| event["type"] == "failed"));
    assert_eq!(upstream.count(), count);

    let mut reply = server::Reply::json(server::answer());
    reply.delay = Duration::from_secs(1);
    *upstream.state.reply.lock().unwrap() = reply;
    let body = json!({"prompt":"A cancelled request"});
    let response = send(&router, &app, "caller", body.clone(), Some("cancel"), None).await;
    let run = response.headers()["x-exoharness-run-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let (status, _) = direct(
        &router,
        &app,
        "caller",
        "POST",
        &format!("/v1/external/runs/{run}/cancel"),
        json!({}),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cancelled = events(response).await;
    assert!(
        cancelled
            .iter()
            .any(|(_, event)| event["type"] == "cancelled")
    );
    let count = upstream.count();
    let replay = events(send(&router, &app, "caller", body, Some("cancel"), None).await).await;
    assert!(replay.iter().any(|(_, event)| event["type"] == "cancelled"));
    assert_eq!(upstream.count(), count);
    tasks.close().await;
}

#[tokio::test]
async fn changing_assistant_updates_default_without_exposing_or_reexecuting_old_runs() {
    let f = support::fixture().await;
    let upstream = server::Server::new(server::Reply::json(server::answer())).await;
    let (router, tasks, _stop) = external(&f, &upstream).await;
    let app = create_direct_app(&f, "change_default", false).await;
    let body = json!({"prompt":"First assistant"});
    let response = send(&router, &app, "caller", body.clone(), Some("first"), None).await;
    let old = response.headers()["x-exoharness-session-id"].clone();
    complete(&events(response).await);
    let (cookie, csrf) = support::admin_login(&f).await;
    let mut input = app["application"].clone();
    input.as_object_mut().unwrap().remove("revision");
    input["assistant_id"] = json!("private");
    let changed=support::request(&f.admin,9797,"PUT","/v1/management/external-applications/change_default",json!({"application":input,"expected_revision":app["application"]["revision"],"rotate_secret":false}),Some(&cookie),Some(&csrf)).await;
    assert_eq!(changed.status, StatusCode::OK);
    let response = send(
        &router,
        &app,
        "caller",
        json!({"prompt":"New assistant"}),
        Some("second"),
        None,
    )
    .await;
    assert_ne!(response.headers()["x-exoharness-session-id"], old);
    complete(&events(response).await);
    assert_eq!(
        send(&router, &app, "caller", body, Some("first"), None)
            .await
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(upstream.count(), 2);
    tasks.close().await;
}

#[tokio::test]
async fn disconnect_during_admission_does_not_drop_the_owned_submission() {
    let mut f = support::fixture().await;
    let namespace = format!("direct_admission_{}", std::process::id());
    let ns = namespace.clone();
    let store = tokio::task::spawn_blocking(move || {
        let url = std::env::var("EXOHARNESS_PRO_TEST_DATABASE_URL").unwrap();
        let store = exoharness_storage_postgres::PostgresStore::connect(&url, &ns).unwrap();
        store.migrate().unwrap();
        store
    })
    .await
    .unwrap();
    f.admin_state.execution = Arc::new(exoharness_api::ExecutionService(store));
    let upstream = server::Server::new(server::Reply::json(server::answer())).await;
    let (router, tasks, _stop) = external(&f, &upstream).await;
    let app = create_direct_app(&f, "disconnect_admission", false).await;
    let (_, session) = direct(
        &router,
        &app,
        "caller",
        "POST",
        "/v1/external/sessions",
        json!({"title":"Blocked admission"}),
        Some("existing"),
    )
    .await;
    let sid = session["id"].as_str().unwrap().to_owned();
    let (locked, ready) = tokio::sync::oneshot::channel();
    let (release, unblock) = std::sync::mpsc::channel();
    let blocker = tokio::task::spawn_blocking(move || {
        let url = std::env::var("EXOHARNESS_PRO_TEST_DATABASE_URL").unwrap();
        let mut conn = postgres::Client::connect(&url, postgres::NoTls).unwrap();
        let mut tx = conn.transaction().unwrap();
        tx.query_one(
            &format!("SELECT id FROM {namespace}.execution_sessions WHERE id=$1 FOR UPDATE"),
            &[&sid],
        )
        .unwrap();
        locked.send(()).unwrap();
        let _ = unblock.recv();
        tx.commit().unwrap();
    });
    ready.await.unwrap();
    let request_router = router.clone();
    let request_app = app.clone();
    let pending = tokio::spawn(async move {
        send(
            &request_router,
            &request_app,
            "caller",
            json!({"prompt":"Survive admission disconnect"}),
            Some("disconnect"),
            None,
        )
        .await
    });
    let mut waiting = false;
    for _ in 0..100 {
        waiting=tokio::task::spawn_blocking(||{
            let url=std::env::var("EXOHARNESS_PRO_TEST_DATABASE_URL").unwrap();
            let mut conn=postgres::Client::connect(&url,postgres::NoTls).unwrap();
            conn.query_one("SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND wait_event_type='Lock' AND query LIKE '%LIMIT 1 FOR UPDATE OF s%')",&[]).unwrap().get::<_,bool>(0)
        }).await.unwrap();
        if waiting {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(waiting, "admission must reach the controlled database lock");
    pending.abort();
    let _ = pending.await;
    release.send(()).unwrap();
    blocker.await.unwrap();
    let response = send(
        &router,
        &app,
        "caller",
        json!({"prompt":"Survive admission disconnect"}),
        Some("disconnect"),
        None,
    )
    .await;
    complete(&events(response).await);
    assert_eq!(upstream.count(), 1);
    tasks.close().await;
}

#[tokio::test]
async fn direct_stream_reuses_session_and_replays_durable_receipt_without_execution() {
    let f = support::fixture().await;
    let mut reply = server::Reply::json(Value::Null);
    reply.content_type = "text/event-stream";
    reply.chunked = true;
    reply.body = format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        json!({"id":"stream","choices":[{"index":0,"delta":{"role":"assistant","content":"O"}}]}),
        json!({"id":"stream","choices":[{"index":0,"delta":{"content":"K"}}]}),
        json!({"id":"stream","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]})
    );
    let upstream = server::Server::new(reply).await;
    let (router, tasks, _stop) = external(&f, &upstream).await;
    let app = create_direct_app(&f, "stream", false).await;
    let body = json!({"prompt":"First direct message","stream":true});
    let response = send(
        &router,
        &app,
        "caller",
        body.clone(),
        Some("message-1"),
        None,
    )
    .await;
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["x-accel-buffering"], "no");
    assert_eq!(response.headers()["idempotency-replayed"], "false");
    let session = response.headers()["x-exoharness-session-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let run = response.headers()["x-exoharness-run-id"]
        .to_str()
        .unwrap()
        .to_owned();
    let original = events(response).await;
    assert_eq!(original[0].1["type"], "accepted");
    assert_eq!(original[0].1["run_id"], run);
    assert_eq!(original[0].1["session_id"], session);
    complete(&original);
    assert!(
        original
            .iter()
            .any(|(_, event)| event["type"] == "text_delta")
    );
    assert_eq!(upstream.count(), 1);

    // A new router/runtime uses only the persisted receipt, not process memory.
    let (restarted, fresh_tasks, _fresh_stop) = external(&f, &upstream).await;
    let replay = send(
        &restarted,
        &app,
        "caller",
        body.clone(),
        Some("message-1"),
        None,
    )
    .await;
    assert_eq!(replay.headers()["idempotency-replayed"], "true");
    assert_eq!(replay.headers()["x-exoharness-run-id"], run);
    complete(&events(replay).await);
    assert_eq!(upstream.count(), 1);
    let last = original.iter().filter_map(|(id, _)| *id).max().unwrap();
    let resumed = events(
        send(
            &restarted,
            &app,
            "caller",
            body.clone(),
            Some("message-1"),
            Some(&(last - 1).to_string()),
        )
        .await,
    )
    .await;
    complete(&resumed);
    assert!(
        resumed
            .iter()
            .filter_map(|(id, _)| *id)
            .all(|id| id > last - 1)
    );
    let acknowledged = events(
        send(
            &restarted,
            &app,
            "caller",
            body.clone(),
            Some("message-1"),
            Some(&last.to_string()),
        )
        .await,
    )
    .await;
    assert_eq!(
        acknowledged.len(),
        1,
        "already acknowledged terminal result closes without reexecution"
    );
    assert_eq!(
        send(
            &restarted,
            &app,
            "caller",
            body.clone(),
            Some("message-1"),
            Some("999999")
        )
        .await
        .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &restarted,
            &app,
            "caller",
            json!({"prompt":"Conflicting content"}),
            Some("message-1"),
            None
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    assert_eq!(upstream.count(), 1);

    let second = send(
        &restarted,
        &app,
        "caller",
        json!({"prompt":"Second message"}),
        Some("message-2"),
        None,
    )
    .await;
    assert_eq!(second.headers()["x-exoharness-session-id"], session);
    complete(&events(second).await);
    assert_eq!(upstream.count(), 2);
    let (_, history) = direct(
        &restarted,
        &app,
        "caller",
        "GET",
        &format!("/v1/external/sessions/{session}"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(history["turns"].as_array().unwrap().len(), 2);
    tasks.close().await;
    fresh_tasks.close().await;
}

#[tokio::test]
async fn concurrent_delivery_and_disconnected_stream_submit_one_model_request() {
    let f = support::fixture().await;
    let mut reply = server::Reply::json(server::answer());
    reply.delay = Duration::from_millis(400);
    let upstream = server::Server::new(reply).await;
    let (router, tasks, _stop) = external(&f, &upstream).await;
    let app = create_direct_app(&f, "concurrent_stream", false).await;
    let body = json!({"prompt":"One message delivered concurrently"});
    let (a, b, c) = tokio::join!(
        send(&router, &app, "caller", body.clone(), Some("one"), None),
        send(&router, &app, "caller", body.clone(), Some("one"), None),
        send(&router, &app, "caller", body.clone(), Some("one"), None)
    );
    let run = a.headers()["x-exoharness-run-id"].clone();
    assert_eq!(b.headers()["x-exoharness-run-id"], run);
    assert_eq!(c.headers()["x-exoharness-run-id"], run);
    assert_eq!(
        [&a, &b, &c]
            .iter()
            .filter(|r| r.headers()["idempotency-replayed"] == "false")
            .count(),
        1
    );
    drop(a);
    drop(b);
    drop(c);
    // A different message cannot overwrite a busy conversation.
    assert_eq!(
        send(
            &router,
            &app,
            "caller",
            json!({"prompt":"Another message"}),
            Some("two"),
            None
        )
        .await
        .status(),
        StatusCode::CONFLICT
    );
    let resumed = events(send(&router, &app, "caller", body, Some("one"), None).await).await;
    complete(&resumed);
    assert_eq!(upstream.count(), 1);
    // Rejected busy input must leave no poisoned message receipt.
    let second = events(
        send(
            &router,
            &app,
            "caller",
            json!({"prompt":"Another message"}),
            Some("two"),
            None,
        )
        .await,
    )
    .await;
    complete(&second);
    assert_eq!(upstream.count(), 2);
    tasks.close().await;
}

#[tokio::test]
async fn default_chat_is_scoped_to_user_and_application_and_adopts_existing_session() {
    let f = support::fixture().await;
    let upstream = server::Server::new(server::Reply::json(server::answer())).await;
    let (router, tasks, _stop) = external(&f, &upstream).await;
    let app = create_direct_app(&f, "isolation_a", false).await;
    let other = create_direct_app(&f, "isolation_b", false).await;
    let (_, existing) = direct(
        &router,
        &app,
        "caller-a",
        "POST",
        "/v1/external/sessions",
        json!({"title":"Existing conversation"}),
        Some("existing"),
    )
    .await;
    let mut sessions = Vec::new();
    let mut runs = Vec::new();
    for (application, user) in [(&app, "caller-a"), (&app, "watch-a"), (&other, "caller-a")] {
        let response = send(
            &router,
            application,
            user,
            json!({"prompt":"Isolated message"}),
            Some("same-key"),
            None,
        )
        .await;
        sessions.push(
            response.headers()["x-exoharness-session-id"]
                .to_str()
                .unwrap()
                .to_owned(),
        );
        runs.push(
            response.headers()["x-exoharness-run-id"]
                .to_str()
                .unwrap()
                .to_owned(),
        );
        complete(&events(response).await);
    }
    assert_eq!(sessions[0], existing["id"]);
    assert_ne!(sessions[0], sessions[1]);
    assert_ne!(sessions[0], sessions[2]);
    assert_ne!(sessions[1], sessions[2]);
    for (application, user) in [(&app, "watch-a"), (&other, "caller-a")] {
        let (status, _) = direct(
            &router,
            application,
            user,
            "GET",
            &format!("/v1/external/runs/{}/events", runs[0]),
            Value::Null,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(upstream.count(), 3);
    tasks.close().await;
}

#[tokio::test]
async fn invalid_input_and_missing_stream_permission_never_submit_execution() {
    let f = support::fixture().await;
    let upstream = server::Server::new(server::Reply::json(server::answer())).await;
    let (router, tasks, _stop) = external(&f, &upstream).await;
    let app = create_direct_app(&f, "invalid_stream", false).await;
    for (body, key, after, expected) in [
        (
            json!({"prompt":"Hello"}),
            None,
            None,
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"prompt":" "}),
            Some("empty"),
            None,
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"prompt":"x".repeat(32769)}),
            Some("large"),
            None,
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"prompt":"Hello","stream":false}),
            Some("non-stream"),
            None,
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"prompt":"Hello","device_id":"retired"}),
            Some("device"),
            None,
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"prompt":"Hello"}),
            Some("cursor"),
            Some("invalid"),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"prompt":"Hello"}),
            Some("unknown"),
            Some("12"),
            StatusCode::CONFLICT,
        ),
    ] {
        assert_eq!(
            send(&router, &app, "caller", body, key, after)
                .await
                .status(),
            expected
        );
    }
    let (cookie, csrf) = support::admin_login(&f).await;
    let mut input = app["application"].clone();
    input.as_object_mut().unwrap().remove("revision");
    input["scopes"] = json!(["sessions:write"]);
    let updated=support::request(&f.admin,9797,"PUT","/v1/management/external-applications/invalid_stream",json!({"application":input,"expected_revision":app["application"]["revision"],"rotate_secret":false}),Some(&cookie),Some(&csrf)).await;
    assert_eq!(updated.status, StatusCode::OK);
    assert_eq!(
        send(
            &router,
            &app,
            "caller",
            json!({"prompt":"No stream permission"}),
            Some("denied"),
            None
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
    let store = f.admin_state.execution.0.clone();
    assert!(
        tokio::task::spawn_blocking(move || store.sessions(None, 100).unwrap())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(upstream.count(), 0);
    tasks.close().await;
}

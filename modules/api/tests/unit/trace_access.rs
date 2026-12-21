use super::*;
const ADMIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const VIEWER: &str = "vvvvvvvvvvvvvvvvvvvvvvvvvvvvvvvv";
async fn get(router: &Router, path: &str, token: &str) -> (StatusCode, Value) {
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(path)
                .header("host", "127.0.0.1:9797")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn trace_diagnostics_remain_admin_only_for_all_pages() {
    let upstream = server::Server::new(server::Reply::json(server::answer())).await;
    let f = fixture(&upstream).await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    let api = ApiState {
        execution: Arc::new(ExecutionService(f.store.clone())),
        credentials: Arc::new(
            Credentials::from_json(
                &json!([
                    {"id":"admin","role":"admin","token":ADMIN},
                    {"id":"viewer","role":"chat","token":VIEWER},
                    {"id":"user","role":"user","token":USER}
                ])
                .to_string(),
            )
            .unwrap(),
        ),
        surface: Surface::Management,
        port: 9797,
        stop: f._stop.subscribe(),
    };
    let assistants =
        Arc::new(Assistants::initialize(&f._root.path().join("trace-assistants")).unwrap());
    let router = exoharness_api::management_router(api, assistants);
    let sessions = format!("/v1/trace/sessions?session_id={session}");
    let runs = format!("/v1/trace/runs?session_id={session}");
    let detail = format!("/v1/trace/runs/{run}?event_limit=1&compact=true");
    let part = format!("/v1/trace/runs/{run}/invocation?invocation_id=absent&part=arguments");
    for path in [&sessions, &runs, &detail, &part] {
        for token in [USER, VIEWER] {
            assert_eq!(get(&router, path, token).await.0, StatusCode::FORBIDDEN);
        }
    }
    assert_eq!(get(&router, &part, ADMIN).await.0, StatusCode::NOT_FOUND);
    let (status, rows) = get(&router, &sessions, ADMIN).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rows[0]["latest_run_id"], run);
    assert_eq!(rows[0]["attention_count"], 0);
    assert!(rows[0]["latest_attention_run_id"].is_null());
    let (status, page) = get(&router, &detail, ADMIN).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["diagnostic_events"], json!([]));
    assert_eq!(page["diagnostics_truncated"], false);
    assert_eq!(page["events"].as_array().unwrap().len(), 1);
    assert_eq!(upstream.count(), 1);
}

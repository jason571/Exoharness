use super::*;

#[tokio::test]
async fn cancelling_after_delivery_does_not_reuse_previous_usage_or_hide_saved_files() {
    let f=fixture(vec![tool("activate_tools",json!({"names":["sandbox_run"]})),
        tool("sandbox_run",json!({"runtime":"python","entrypoint":"main.py","files":{"main.py":"from pathlib import Path\nPath('final.txt').write_text('committed')\n"},"output_files":["final.txt"]})),
        json!({"fixture_pause_response":true})],true).await;
    let (session, run) = start(&f).await;
    let mut waiting = false;
    for _ in 0..600 {
        if f.upstream.paused.load(Ordering::SeqCst)
            && f.upstream.requests.lock().unwrap().len() == 3
        {
            waiting = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        waiting,
        "third request must be in flight after two committed model receipts"
    );
    let cancelled = f
        .router
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(format!("/v1/runs/{run}/cancel"))
                .header("host", "127.0.0.1:9798")
                .header("authorization", format!("Bearer {TOKEN}"))
                .header("content-type", "application/json")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cancelled.status(), StatusCode::OK);
    assert_eq!(terminal(&f, &run).await, RunState::Cancelled);
    let mut detail = Value::Null;
    for _ in 0..300 {
        let store = f.store.clone();
        let saved_run = run.clone();
        detail = tokio::task::spawn_blocking(move || store.trace_run(&saved_run, 0, 500).unwrap())
            .await
            .unwrap();
        if detail["model_calls"][2]["status"] == "failed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(detail["model_calls"][0]["usage"]["total_tokens"], 130);
    assert_eq!(detail["model_calls"][1]["usage"]["total_tokens"], 130);
    assert_eq!(
        detail["model_calls"][2]["usage"]["total_tokens"],
        Value::Null
    );
    assert!(
        detail["model_calls"][2]["output"]["proposed_calls"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let mut history = Value::Null;
    for _ in 0..300 {
        let store = f.store.clone();
        let saved_session = session.clone();
        history = tokio::task::spawn_blocking(move || {
            store
                .conversation_detail("user", &saved_session, None, 8)
                .unwrap()
        })
        .await
        .unwrap();
        if history["turns"][0]["response"]["artifacts"]
            .as_array()
            .is_some_and(|a| !a.is_empty())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(history["turns"][0]["run_status"], "cancelled");
    assert_eq!(
        history["turns"][0]["response"]["artifacts"][0]["filename"],
        "final.txt"
    );
    assert_eq!(history["turns"][0]["response"]["partial_result"], true);
    assert_eq!(
        history["turns"][0]["response"]["usage"]["total_tokens"],
        Value::Null
    );
    let mut late = history["turns"][0]["response"].clone();
    late["answer"] = json!("late answer must not replace cancellation");
    let store = f.store.clone();
    let saved_session = session.clone();
    let saved_run = run.clone();
    tokio::task::spawn_blocking(move || {
        store
            .finish_chat("user", &saved_session, &saved_run, late, None)
            .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(terminal(&f, &run).await, RunState::Cancelled);
    assert_eq!(f.upstream.requests.lock().unwrap().len(), 3);
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

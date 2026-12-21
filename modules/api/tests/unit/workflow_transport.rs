use super::*;
fn sample(root: &Path) -> Profile {
    serde_json::from_value(json!({
        "namespace":"demo","client_id":"app","user_id":"worker","assistant_id":"assistant","skill":"sample",
        "resources":{"template":"references/demo.json"},
        "workflows":{"demo.print":{"title":"Print","tasks":["Print"],"tools":["print_file"]}},
        "socket_dir":root,"callback":"worker.sock","inputs":[root.join("assets")],"outputs":root.join("out")
    })).unwrap()
}
#[test]
fn rejects_unknown_ambiguous_or_unscoped_tasks() {
    let mut cfg = sample(Path::new("/tmp/example"));
    cfg.validate().unwrap();
    assert_eq!(cfg.task("Print").unwrap().0, "demo.print");
    assert!(cfg.task("Other").is_err());
    cfg.workflows
        .get_mut("demo.print")
        .unwrap()
        .tasks
        .push("Print".into());
    assert!(cfg.validate().is_err());
    let mut cfg = sample(Path::new("/tmp/example"));
    cfg.callback = "../escape.sock".into();
    assert!(cfg.validate().is_err());
    let mut cfg = sample(Path::new("/tmp/example"));
    cfg.namespace = "other".into();
    assert!(cfg.validate().is_err());
}
#[test]
fn file_transfer_is_limited_to_declared_paths_and_run() {
    let root = tempfile::tempdir().unwrap();
    let cfg = sample(root.path());
    let id = "a".repeat(32);
    let job = cfg.outputs.join(&id);
    std::fs::create_dir_all(&job).unwrap();
    std::fs::create_dir(&cfg.inputs[0]).unwrap();
    let src = cfg.inputs[0].join("sample");
    std::fs::write(&src, b"test").unwrap();
    allowed(&cfg, &src, false, &id).unwrap();
    allowed(&cfg, &job.join("result"), true, &id).unwrap();
    assert!(allowed(&cfg, &job.join("result"), true, &"f".repeat(32)).is_err());
    assert!(allowed(&cfg, &src, true, &id).is_err());
    let other = root.path().join("private");
    std::fs::write(&other, b"private").unwrap();
    std::os::unix::fs::symlink(&other, cfg.inputs[0].join("link")).unwrap();
    assert!(allowed(&cfg, &cfg.inputs[0].join("link"), false, &id).is_err());
}

#[tokio::test]
async fn callback_carries_only_registered_workflow_messages_over_a_private_socket() {
    let root = tempfile::tempdir().unwrap();
    let listener = bind(&root.path().join("worker.sock")).await.unwrap();
    let (tx, mut rx) = mpsc::channel(4);
    let router = Router::new().route(
        "/workflow",
        post(move |Json(msg): Json<Value>| {
            let tx = tx.clone();
            async move {
                tx.send(msg).await.unwrap();
                StatusCode::NO_CONTENT
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = WorkflowClient(root.path().join("worker.sock"));
    client.validate("demo.print", &json!({})).await.unwrap();
    client
        .validate_plan(&json!({"template":"text"}))
        .await
        .unwrap();
    client.enqueue("id", "demo.print", json!({})).await.unwrap();
    client.cancel("id").await;
    assert_eq!(
        rx.recv().await.unwrap()["Validate"]["workflow"],
        "demo.print"
    );
    assert_eq!(
        rx.recv().await.unwrap()["ValidatePlan"]["plan"]["template"],
        "text"
    );
    assert_eq!(rx.recv().await.unwrap()["Enqueue"]["run"], "id");
    assert_eq!(rx.recv().await.unwrap()["Cancel"]["run"], "id");
    server.abort();
}

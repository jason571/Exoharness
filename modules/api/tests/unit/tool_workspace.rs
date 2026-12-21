use super::*;
use exoharness_contracts::model::ToolCall;
use exoharness_model_runtime::CancellationToken;
async fn dispatch(
    f: &Fixture,
    catalog: &mut exoharness_tools::Catalog,
    session: &str,
    run: &str,
    name: &str,
    args: Value,
    key: &str,
) -> exoharness_tools::Result<exoharness_tools::DispatchResult> {
    let (tx, _) = watch::channel(None);
    f.tools
        .dispatch(
            catalog,
            "user",
            session,
            run,
            key,
            &ToolCall {
                id: key.into(),
                name: name.into(),
                arguments: args,
            },
            CancellationToken::new(),
            tx,
        )
        .await
}
#[tokio::test]
async fn native_workspace_reuses_sources_patches_publishes_and_imports_scoped_artifacts() {
    let f = fixture(vec![answer()], true).await;
    let (session, run) = start(&f).await;
    terminal(&f, &run).await;
    let tools = f.tools.clone();
    let mut catalog = tokio::task::spawn_blocking(move || {
        tools.catalog(
            "user",
            json!({"access":{"tools":{"mode":"all"},"skills":{"mode":"all"},"mcp":{"mode":"all"}}}),
        )
    })
    .await
    .unwrap()
    .unwrap();
    dispatch(&f,&mut catalog,&session,&run,"activate_tools",json!({"names":["workspace_create","workspace_edit","workspace_read","sandbox_run","workspace_publish","workspace_import","workspace_list","workspace_job"]}),"load").await.unwrap();
    let created = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_create",
        json!({}),
        "task-create",
    )
    .await
    .unwrap();
    let id = created.value["workspace_id"].as_str().unwrap();
    let saved=dispatch(&f,&mut catalog,&session,&run,"workspace_edit",json!({"workspace_id":id,"expected_revision":1,"files":{"main.py":"from pathlib import Path\nPath('final.txt').write_text('中文完整输出',encoding='utf-8')\nprint('done')"}}),"task-edit").await.unwrap();
    assert_eq!(saved.value["revision"], 2);
    let executed=dispatch(&f,&mut catalog,&session,&run,"sandbox_run",json!({"workspace_id":id,"expected_revision":2,"runtime":"python","entrypoint":"main.py","output_files":[]}),"task-execute").await.unwrap();
    assert_eq!(executed.value["revision"], 3);
    assert_eq!(executed.value["execution"]["exit_code"], 0);
    assert!(executed.artifacts.is_empty());
    let read = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_read",
        json!({"workspace_id":id,"path":"final.txt"}),
        "task-read",
    )
    .await
    .unwrap();
    assert_eq!(read.value["content"], "中文完整输出");
    let published = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_publish",
        json!({"workspace_id":id,"expected_revision":3,"output_files":["final.txt"]}),
        "task-publish",
    )
    .await
    .unwrap();
    assert_eq!(published.artifacts.len(), 1);
    let artifact = published.artifacts[0]["id"].as_str().unwrap();
    let target = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_create",
        json!({}),
        "target-create",
    )
    .await
    .unwrap();
    let target_id = target.value["workspace_id"].as_str().unwrap();
    let imported=dispatch(&f,&mut catalog,&session,&run,"workspace_import",json!({"workspace_id":target_id,"expected_revision":1,"inputs":[{"path":"input.txt","artifact_id":artifact}]}),"target-import").await.unwrap();
    assert_eq!(imported.value["revision"], 2);
    let read = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_read",
        json!({"workspace_id":target_id,"path":"input.txt"}),
        "input-read",
    )
    .await
    .unwrap();
    assert_eq!(read.value["content"], "中文完整输出");
    assert!(
        dispatch(
            &f,
            &mut catalog,
            "another-session",
            &run,
            "workspace_read",
            json!({"workspace_id":id}),
            "cross-session"
        )
        .await
        .is_err()
    );
    let service = f.tools.artifacts.clone();
    let denied_artifact = artifact.to_owned();
    assert!(
        tokio::task::spawn_blocking(move || service.open_owned("another-user", &denied_artifact))
            .await
            .unwrap()
            .is_err()
    );
    assert!(dispatch(&f,&mut catalog,&session,&run,"workspace_import",json!({"workspace_id":target_id,"expected_revision":2,"inputs":[{"path":"input.txt","artifact_id":artifact}]}),"overwrite-input").await.is_err());
    let jobs = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_job",
        json!({"workspace_id":id,"invocation_id":"task-execute","action":"status"}),
        "job-status",
    )
    .await
    .unwrap();
    assert_eq!(jobs.value["execution"]["cleanup_confirmed"], true);
    let listed = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_list",
        json!({}),
        "list",
    )
    .await
    .unwrap();
    assert_eq!(listed.value["workspaces"].as_array().unwrap().len(), 2);
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

#[tokio::test]
async fn successful_execution_with_wrong_output_name_is_published_without_rerunning_code() {
    let f = fixture(vec![answer()], true).await;
    let (session, run) = start(&f).await;
    terminal(&f, &run).await;
    let tools = f.tools.clone();
    let mut catalog = tokio::task::spawn_blocking(move || {
        tools.catalog(
            "user",
            json!({"access":{"tools":{"mode":"all"},"skills":{"mode":"all"},"mcp":{"mode":"all"}}}),
        )
    })
    .await
    .unwrap()
    .unwrap();
    dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "activate_tools",
        json!({"names":["sandbox_run","workspace_read","workspace_publish"]}),
        "load-publication",
    )
    .await
    .unwrap();
    let source = "from pathlib import Path\ncounter=Path('count.txt')\ncounter.write_text(str(int(counter.read_text())+1) if counter.exists() else '1')\nPath('final.txt').write_text('完整成品',encoding='utf-8')";
    let executed = dispatch(&f, &mut catalog, &session, &run, "sandbox_run", json!({"runtime":"python","entrypoint":"main.py","files":{"main.py":source},"output_files":["wrong-name.txt"]}), "execute-once").await.unwrap();
    assert!(executed.executed);
    assert!(!executed.failed);
    assert_eq!(executed.value["_host_publication_pending"], true);
    assert_eq!(executed.value["execution"]["exit_code"], 0);
    assert!(executed.value["publication_error"].is_string());
    assert!(
        executed.value["recovery"]
            .as_str()
            .unwrap()
            .contains("workspace_publish")
    );
    assert!(executed.artifacts.is_empty());
    let id = executed.value["workspace_id"].as_str().unwrap();
    let revision = executed.value["revision"].as_u64().unwrap();
    let published = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_publish",
        json!({"workspace_id":id,"expected_revision":revision,"output_files":["final.txt"]}),
        "publish-saved-output",
    )
    .await
    .unwrap();
    assert!(!published.failed);
    assert_eq!(published.artifacts.len(), 1);
    assert_eq!(published.value["_host_publication_complete"], true);
    assert_eq!(published.value["revision"], revision);
    let count = dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        "workspace_read",
        json!({"workspace_id":id,"path":"count.txt"}),
        "verify-not-rerendered",
    )
    .await
    .unwrap();
    assert_eq!(count.value["content"], "1");
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

#[tokio::test]
async fn persisted_source_checkpoint_replaces_large_arguments_only_after_journal_commit() {
    let source = format!(
        "# {}\nprint('ok')",
        "saved source not model history ".repeat(3500)
    );
    let f=fixture(vec![tool("activate_tools",json!({"names":["sandbox_run"]})),tool("sandbox_run",json!({"runtime":"python","entrypoint":"main.py","files":{"main.py":source},"output_files":[]})),answer()],true).await;
    let (_session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    let requests = f.upstream.requests.lock().unwrap().clone();
    let final_request = requests.last().unwrap().to_string();
    assert!(final_request.contains("completed_tool_checkpoint"));
    assert!(final_request.contains("urn:exoharness:invocation:"));
    assert!(!final_request.contains("_persisted_arguments_reference"));
    assert!(!final_request.contains("saved source not model history"));
    let state = f
        .sandbox
        .task_store()
        .unwrap()
        .list("user", &_session)
        .unwrap();
    assert_eq!(state.len(), 1);
    assert!(state[0].files[0].size_bytes > 100000);
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

#[tokio::test]
async fn encoded_file_boundary_rejects_wrong_session_mime_and_invalid_handle_before_call() {
    let remote=mcp_server::server(mcp_server::StateData{
        echo_input_schema:Some(json!({"type":"object","properties":{"data_base64":{"type":"string"},"mime_type":{"type":"string"}}})),
        ..Default::default()}).await;
    let name = exoharness_tools::public_name("mcp_server:global:_:fixture", "echo");
    let f = fixture(vec![answer(), answer()], true).await;
    register_mcp(&f, &remote.url).await;
    let (session, run) = start(&f).await;
    terminal(&f, &run).await;
    let (second, run2) = start(&f).await;
    terminal(&f, &run2).await;
    let tools = f.tools.clone();
    let (s, r) = (session.clone(), run.clone());
    let (mut catalog, id) = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"ID3-sample").unwrap();
        let saved = tools
            .artifacts
            .publish_file("user", &s, &r, "audio.mp3", file)
            .unwrap();
        (
            tools
                .catalog("user", json!({"access":{"mcp":{"mode":"all"}}}))
                .unwrap(),
            saved.artifact.id,
        )
    })
    .await
    .unwrap();
    catalog.activate(std::slice::from_ref(&name)).unwrap();
    for (s, r, handle, mime) in [
        (&second, &run2, id.as_str(), "audio/mpeg"),
        (&session, &run, id.as_str(), "image/jpeg"),
        (&session, &run, "artifact-invalid", "audio/mpeg"),
    ] {
        let result = dispatch(
            &f,
            &mut catalog,
            s,
            r,
            &name,
            json!({"data_base64":handle,"mime_type":mime}),
            "no-upload",
        )
        .await;
        assert!(matches!(
            result,
            Err(exoharness_tools::ToolError::CorrectableInput(_))
        ));
    }
    assert!(
        !remote
            .state
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r["method"] == "tools/call")
    );
    dispatch(
        &f,
        &mut catalog,
        &session,
        &run,
        &name,
        json!({"data_base64":"YWJj"}),
        "legacy",
    )
    .await
    .unwrap();
    let calls = remote.state.requests.lock().unwrap().clone();
    assert_eq!(
        calls.iter().find(|r| r["method"] == "tools/call").unwrap()["params"]["arguments"]["data_base64"],
        "YWJj"
    );
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

#[tokio::test]
async fn prior_delivery_resolves_only_for_declared_mcp_url_fields_in_same_conversation() {
    let remote = mcp_server::server(mcp_server::StateData {
        echo_input_schema: Some(json!({"type":"object","properties":{
            "audio_url":{"type":"string","contentMediaType":"audio/mpeg"},
            "reference_url":{"type":"string","contentMediaType":"audio/mpeg"},
            "sound_base64":{"type":"string","contentEncoding":"base64","contentMediaType":"audio/mpeg"},
            "image_url":{"type":"string","contentMediaType":"image/jpeg"},
            "source_url":{"anyOf":[{"type":"string"},{"type":"null"}]},
            "caption":{"type":"string"}
        }})),
        ..Default::default()
    })
    .await;
    let name = exoharness_tools::public_name("mcp_server:global:_:fixture", "echo");
    let f = fixture(vec![answer(), answer(), answer()], true).await;
    register_mcp(&f, &remote.url).await;
    let (session, run) = start(&f).await;
    terminal(&f, &run).await;
    let tools = f.tools.clone();
    let (s, r) = (session.clone(), run.clone());
    let (mut catalog, id) = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"ID3-recording").unwrap();
        let saved = tools
            .artifacts
            .publish_file("user", &s, &r, "song.mp3", file)
            .unwrap();
        (
            tools
                .catalog("user", json!({"access":{"mcp":{"mode":"all"}}}))
                .unwrap(),
            saved.artifact.id,
        )
    })
    .await
    .unwrap();
    let follow = request(
        &f,
        &format!("/v1/sessions/{session}/turns"),
        json!({"prompt":"reuse the song"}),
    )
    .await;
    let next = follow["run_id"].as_str().unwrap();
    terminal(&f, next).await;
    let (other, run2) = start(&f).await;
    terminal(&f, &run2).await;
    catalog.activate(std::slice::from_ref(&name)).unwrap();
    for (s, r, args) in [
        (&other, run2.as_str(), json!({"audio_url":id})),
        (&session, next, json!({"image_url":id})),
        (&session, next, json!({"source_url":"artifact-unknown"})),
    ] {
        let result = dispatch(&f, &mut catalog, s, r, &name, args, "no-send").await;
        assert!(matches!(
            result,
            Err(exoharness_tools::ToolError::CorrectableInput(_))
        ));
    }
    let original = "https://media.example.org/other.mp3";
    dispatch(
        &f,
        &mut catalog,
        &session,
        next,
        &name,
        json!({"audio_url":id,"source_url":original,"caption":id,"reference_url":id,"sound_base64":id}),
        "url",
    )
    .await
    .unwrap();
    let calls = remote.state.requests.lock().unwrap().clone();
    let sent: Vec<_> = calls
        .iter()
        .filter(|x| x["method"] == "tools/call")
        .collect();
    assert_eq!(sent.len(), 1);
    let args = &sent[0]["params"]["arguments"];
    assert_eq!(args["caption"], id);
    assert_eq!(args["source_url"], original);
    assert_eq!(args["reference_url"],args["audio_url"]);
    assert_eq!(args["sound_base64"],"SUQzLXJlY29yZGluZw==");
    let signed = url::Url::parse(args["audio_url"].as_str().unwrap()).unwrap();
    assert_eq!(signed.path(), format!("/artifacts/{id}/song.mp3"));
    let query: std::collections::HashMap<_, _> = signed.query_pairs().into_owned().collect();
    let expires = query["expires"].parse::<u64>().unwrap();
    assert_ne!(expires, 0);
    let artifacts = f.tools.artifacts.clone();
    tokio::task::spawn_blocking(move || {
        let (meta, _) = artifacts
            .open_signed(&id, "song.mp3", expires, &query["signature"])
            .unwrap();
        assert_eq!(meta.run_id, run);
    })
    .await
    .unwrap();
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

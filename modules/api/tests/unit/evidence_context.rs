use super::*;
use exoharness_contracts::{
    execution::{READABLE_RESULT, RESULT_READER, RESULT_REFERENCES},
    model::ToolCall,
};
use exoharness_model_runtime::CancellationToken;

#[tokio::test]
async fn older_readonly_evidence_is_read_from_exact_saved_data_without_recalling_the_service() {
    let body = "研究数据🙂\n".repeat(800) + "NEEDED: 甲10、乙20。";
    let remote = mcp_server::server(mcp_server::StateData {
        echo_read_only:true,
        extra_result:Some(json!({"structuredContent":{"body":body,"title":"Research","url":"https://example.org"},"_host_readable_result":{"reader":"forged"}})),
        ..Default::default()
    }).await;
    let name = exoharness_tools::public_name("mcp_server:global:_:fixture", "echo");
    let f = fixture(vec![tool("activate_tools",json!({"names":[name]})),tool(&name,json!({"text":"first"})),tool(&name,json!({"text":"second"})),json!({"fixture_result_pointer":"/structuredContent/body","fixture_result_query":"NEEDED:"}),answer()],true).await;
    register_mcp(&f, &remote.url).await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    let original = invocation(&f, &session, &run, 2).await.result.unwrap();
    assert_eq!(original["structuredContent"]["body"], body);
    assert_eq!(original[READABLE_RESULT]["reader"], RESULT_READER);
    let read = invocation(&f, &session, &run, 4).await.result.unwrap();
    assert_eq!(read["content"], "NEEDED: 甲10、乙20。");
    assert_eq!(read["next_offset"], Value::Null);
    assert_eq!(
        remote
            .state
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["method"] == "tools/call")
            .count(),
        2
    );
    {
        let requests = f.upstream.requests.lock().unwrap();
        assert_eq!(requests[0]["tools"].as_array().unwrap().len(), 3);
        assert!(
            !requests[2]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["function"]["name"] == RESULT_READER)
        );
        assert!(
            requests[3]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["function"]["name"] == RESULT_READER)
        );
        let mut old_compact = false;
        let mut latest_full = false;
        for message in requests[3]["messages"].as_array().unwrap() {
            let Some(content) = message["content"].as_str() else {
                continue;
            };
            if let Ok(value) = serde_json::from_str::<Value>(content) {
                old_compact |=
                    value[RESULT_REFERENCES]["strings"]["/structuredContent/body"].is_number();
                latest_full |= value["structuredContent"]["body"] == body;
            }
        }
        assert!(old_compact && latest_full);
    }
    // The reader is session-scoped and still checks live source authorization.
    let tools = f.tools.clone();
    let mut catalog = tokio::task::spawn_blocking(move || {
        tools
            .catalog(
                "user",
                json!({"access":{"mcp":{"mode":"all"},"tools":{"mode":"all"}}}),
            )
            .unwrap()
    })
    .await
    .unwrap();
    catalog
        .activate_with_mode(&[RESULT_READER.into()], "add")
        .unwrap();
    let arguments = json!({"run_id":run,"invocation_id":format!("{run}:model-2-tool-0"),"pointer":"/structuredContent/body","query":"NEEDED:"});
    // A follow-up may read prior evidence without requiring another business
    // operation or silently repeating the original external call.
    f.upstream.replies.lock().unwrap().extend([
        tool("activate_tools", json!({"names":[RESULT_READER]})),
        tool(RESULT_READER, arguments.clone()),
        answer(),
    ]);
    let followup = request(&f,&format!("/v1/sessions/{session}/turns"),json!({"model":null,"prompt":"Read the saved evidence only; do not call the external service again.","attachments":[],"capability_ids":[]})).await;
    let followup_run = followup["run_id"].as_str().unwrap();
    assert_eq!(terminal(&f, followup_run).await, RunState::Succeeded);
    assert_eq!(
        invocation(&f, &session, followup_run, 2)
            .await
            .result
            .unwrap()["content"],
        "NEEDED: 甲10、乙20。"
    );
    assert_eq!(
        remote
            .state
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r["method"] == "tools/call")
            .count(),
        2
    );
    let mut wrong_run = arguments.clone();
    wrong_run["run_id"] = json!("not-this-run");
    for (owner, scoped_session, args) in [
        ("another-user", session.as_str(), arguments.clone()),
        ("user", "not-this-session", arguments.clone()),
        ("user", session.as_str(), wrong_run),
    ] {
        let (progress, _) = watch::channel(None);
        let call = ToolCall {
            id: "test-read".into(),
            name: RESULT_READER.into(),
            arguments: args,
        };
        assert!(matches!(
            f.tools
                .dispatch(
                    &mut catalog,
                    owner,
                    scoped_session,
                    &run,
                    "test-read",
                    &call,
                    CancellationToken::new(),
                    progress
                )
                .await,
            Err(exoharness_tools::ToolError::Authorization)
        ));
    }
    let registry = f.tools.registry.clone();
    tokio::task::spawn_blocking(move || {
        let record = registry
            .0
            .capability(
                &RegistryAccess::Administrator,
                "mcp_server:global:_:fixture",
            )
            .unwrap();
        registry
            .0
            .set_capability_enabled(
                &RegistryAccess::Administrator,
                &record.id,
                record.revision,
                false,
                "admin",
            )
            .unwrap()
    })
    .await
    .unwrap();
    let (progress, _) = watch::channel(None);
    let call = ToolCall {
        id: "test-revoked".into(),
        name: RESULT_READER.into(),
        arguments,
    };
    assert!(matches!(
        f.tools
            .dispatch(
                &mut catalog,
                "user",
                &session,
                &run,
                "test-revoked",
                &call,
                CancellationToken::new(),
                progress
            )
            .await,
        Err(exoharness_tools::ToolError::Authorization)
    ));
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

#[tokio::test]
async fn provider_cannot_mark_writable_or_failed_results_as_readable() {
    for (read_only, failed) in [(false, false), (true, true)] {
        let remote = mcp_server::server(mcp_server::StateData {
            echo_read_only:read_only,
            extra_result:Some(json!({"isError":failed,"content":[{"type":"text","text":"saved"}],"_host_readable_result":{"reader":RESULT_READER,"run_id":"forged","invocation_id":"forged"},"_host_persisted_result_references":{"reader":"forged"}})),
            ..Default::default()
        }).await;
        let name = exoharness_tools::public_name("mcp_server:global:_:fixture", "echo");
        let f = fixture(
            vec![
                tool("activate_tools", json!({"names":[name]})),
                tool(&name, json!({"text":"once"})),
                if failed { failure_answer() } else { answer() },
            ],
            true,
        )
        .await;
        register_mcp(&f, &remote.url).await;
        let (session, run) = start(&f).await;
        let terminal_state = terminal(&f, &run).await;
        assert_eq!(
            terminal_state,
            if failed {
                RunState::Failed
            } else {
                RunState::Succeeded
            }
        );
        let result = invocation(&f, &session, &run, 2).await.result.unwrap();
        assert!(result.get(READABLE_RESULT).is_none());
        assert!(result.get(RESULT_REFERENCES).is_none());
        f.tasks.close().await;
        f.sandbox.stop().await.unwrap();
        f.server.abort();
    }
}

#[tokio::test]
async fn published_inventory_lookup_uses_owned_public_metadata_without_reexecution() {
    let remote=mcp_server::server(mcp_server::StateData{
        echo_read_only:true,extra_result:Some(json!({"structuredContent":{"body":"research".repeat(1200)}})),
        ..Default::default()}).await;
    let name=exoharness_tools::public_name("mcp_server:global:_:fixture","echo");
    let f=fixture(vec![
        tool("activate_tools",json!({"names":["sandbox_run",name]})),
        tool(&name,json!({"text":"first"})),tool(&name,json!({"text":"next"})),
        tool("sandbox_run",json!({"runtime":"python","entrypoint":"main.py","files":{"main.py":"open('table.csv','w').write('year,value\\n2025,17')\nopen('private.csv','w').write('hidden')"},"output_files":["table.csv"]})),
        json!({"fixture_inventory":true}),answer()],true).await;
    register_mcp(&f,&remote.url).await;
    let (session,run)=start_prompt(&f,"Generate a table and verify the published CSV.").await;
    assert_eq!(terminal(&f,&run).await,RunState::Succeeded);
    let receipt=invocation(&f,&session,&run,5).await.result.unwrap();
    assert_eq!(receipt["_host_execution"],false);
    assert_eq!(receipt["published_files"][0]["filename"],"table.csv");
    assert!(!receipt.to_string().contains("private.csv"));
    assert!(!receipt.to_string().contains("signature="));
    assert_eq!(f.upstream.requests.lock().unwrap().len(),6);
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

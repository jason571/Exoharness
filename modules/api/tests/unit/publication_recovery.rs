use super::*;

fn render() -> Value {
    tool(
        "sandbox_run",
        json!({"runtime":"python","entrypoint":"main.py","files":{"main.py":"from pathlib import Path\nPath('final.txt').write_text('完整成品',encoding='utf-8')\nPath('count.txt').write_text('1')\n"},"output_files":["wrong.txt"]}),
    )
}
fn load() -> Value {
    tool(
        "activate_tools",
        json!({"names":["sandbox_run","workspace_publish"]}),
    )
}
fn publish(path: &str) -> Value {
    json!({"fixture_workspace_next":"workspace_publish","fixture_project_arguments":{"output_files":[path]}})
}
async fn close(f: Fixture) {
    f.tasks.close().await;
    f.sandbox.stop().await.unwrap();
    f.server.abort();
}

#[tokio::test]
async fn completed_code_with_wrong_output_name_recovers_only_publication() {
    let f = fixture(vec![load(), render(), publish("final.txt"), answer()], true).await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    let execution = invocation(&f, &session, &run, 2).await;
    assert_eq!(
        execution.state,
        exoharness_contracts::invocation::InvocationState::Succeeded
    );
    let original = execution.result.unwrap();
    assert_eq!(original["execution"]["exit_code"], 0);
    assert_eq!(original["_host_publication_pending"], true);
    assert!(original["artifacts"].as_array().unwrap().is_empty());
    let delivered = invocation(&f, &session, &run, 3).await.result.unwrap();
    assert_eq!(delivered["artifacts"][0]["filename"], "final.txt");
    assert_eq!(delivered["revision"], original["revision"]);
    {
        let requests = f.upstream.requests.lock().unwrap();
        let names: Vec<_> = requests[2]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&"workspace_publish") && names.contains(&"workspace_read"));
        assert!(!names.contains(&"sandbox_run") && !names.contains(&"activate_tools"));
        assert!(requests[2].to_string().contains("final.txt"));
        assert_eq!(requests.len(), 4);
    }
    let work = f
        .sandbox
        .task_store()
        .unwrap()
        .list("user", &session)
        .unwrap();
    assert_eq!(work.len(), 1);
    let count = f
        .sandbox
        .task_store()
        .unwrap()
        .read(
            "user",
            &session,
            &work[0].workspace_id,
            "count.txt",
            0,
            80,
            None,
        )
        .unwrap();
    assert_eq!(count["content"], "1");
    close(f).await;
}

#[tokio::test]
async fn pending_publication_cannot_be_reported_as_finished_text() {
    let f = fixture(vec![load(), render(), answer()], true).await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Failed);
    assert_eq!(
        invocation(&f, &session, &run, 2).await.result.unwrap()["execution"]["exit_code"],
        0
    );
    assert_eq!(f.upstream.requests.lock().unwrap().len(), 3);
    close(f).await;
}

#[tokio::test]
async fn missing_output_reselection_is_bounded_and_never_rerenders() {
    let f = fixture(
        vec![
            load(),
            render(),
            publish("missing-1.txt"),
            publish("missing-2.txt"),
            publish("missing-3.txt"),
            failure_answer(),
        ],
        true,
    )
    .await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Failed);
    for n in 3..=5 {
        let record = invocation(&f, &session, &run, n).await;
        assert_eq!(
            record.state,
            exoharness_contracts::invocation::InvocationState::RejectedBeforeExecution
        );
        assert_eq!(record.result.unwrap()["code_executed"], false);
    }
    {
        let requests = f.upstream.requests.lock().unwrap();
        assert_eq!(requests.len(), 6);
        assert!(requests[5].get("tools").is_none());
        assert!(requests[5]["max_tokens"].as_u64().unwrap() <= 1024);
    }
    close(f).await;
}

#[tokio::test]
async fn publication_checkpoint_discards_a_stale_renderer_and_finishes_existing_output() {
    let mut batch = render();
    let second = render();
    let mut again = second["choices"][0]["message"]["tool_calls"][0].clone();
    again["id"] = json!("second-render");
    batch["choices"][0]["message"]["tool_calls"]
        .as_array_mut()
        .unwrap()
        .push(again);
    let f = fixture(vec![load(), batch, publish("final.txt"), answer()], true).await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    assert_eq!(
        invocation(&f, &session, &run, 2).await.result.unwrap()["execution"]["exit_code"],
        0
    );
    let store = f.store.clone();
    let trace_run = run.clone();
    let trace = tokio::task::spawn_blocking(move || store.trace_run(&trace_run, 0, 1))
        .await
        .unwrap()
        .unwrap();
    let count = trace["invocations"].as_array().unwrap().len();
    assert_eq!(count, 3);
    assert_eq!(f.upstream.requests.lock().unwrap().len(), 4);
    close(f).await;
}

#[tokio::test]
async fn direct_delivery_closes_its_stage_and_explicit_selection_can_create_an_independent_output()
{
    let render = |name: &str| {
        tool(
            "sandbox_run",
            json!({"runtime":"python","entrypoint":"build.py",
        "files":{"build.py":format!("from pathlib import Path\nPath('{name}').write_text('confirmed output')\n")},"output_files":[name]}),
        )
    };
    let f = fixture(
        vec![
            load(),
            render("one.txt"),
            load(),
            render("two.txt"),
            answer(),
        ],
        true,
    )
    .await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    for n in [2, 4] {
        let receipt = invocation(&f, &session, &run, n).await.result.unwrap();
        assert_eq!(receipt["_host_publication_complete"], true);
        assert_eq!(receipt["execution"]["exit_code"], 0);
    }
    let requests = f.upstream.requests.lock().unwrap();
    for index in [2, 4] {
        assert_eq!(requests[index]["tools"].as_array().unwrap().len(), 3);
        assert!(
            requests[index]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["function"]["name"] != "sandbox_run")
        );
        assert!(requests[index]["messages"].to_string().contains("complete"));
    }
    assert!(requests[3]["tools"].to_string().contains("sandbox_run"));
    drop(requests);
    close(f).await;
}

#[tokio::test]
async fn partial_delivery_preserves_table_and_only_runs_new_step_after_edit() {
    let f=fixture(vec![
        load(),
        tool("sandbox_run", json!({"runtime":"python","entrypoint":"data.py","files":{"data.py":"from pathlib import Path\nwith Path('data.csv').open('a') as f: f.write('x,y\\n1,2\\n')\n"},"output_files":["data.csv","figure.svg"]})),
        json!({"fixture_workspace_next":"workspace_edit","fixture_workspace_files":{"plot.py":"from pathlib import Path\nassert Path('data.csv').read_text() == 'x,y\\n1,2\\n'\nPath('figure.svg').write_text('<svg xmlns=\"http://www.w3.org/2000/svg\"><circle r=\"1\"/></svg>')\n"}}),
        json!({"fixture_workspace_next":"sandbox_run","fixture_project_arguments":{"runtime":"python","entrypoint":"plot.py","output_files":["data.csv","figure.svg"]}}),
        answer()],true).await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Succeeded);
    let pending = invocation(&f, &session, &run, 2).await.result.unwrap();
    assert_eq!(pending["_host_missing_outputs"], json!(["figure.svg"]));
    assert!(pending["artifacts"].as_array().unwrap().is_empty());
    let delivered = invocation(&f, &session, &run, 4).await.result.unwrap();
    assert_eq!(pending["workspace_id"], delivered["workspace_id"]);
    assert_eq!(delivered["artifacts"].as_array().unwrap().len(), 2);
    assert_eq!(delivered["published_tables"][0]["text"], "x,y\n1,2\n");
    {
        let req = f.upstream.requests.lock().unwrap();
        assert!(
            !req[2]["tools"]
                .to_string()
                .contains("\"name\":\"sandbox_run\"")
        );
        assert!(req[2]["tools"].to_string().contains("workspace_edit"));
        assert!(req[3]["tools"].to_string().contains("sandbox_run"));
    }
    close(f).await;
}

#[tokio::test]
async fn partial_delivery_cannot_replay_original_script_after_workspace_edit() {
    let f=fixture(vec![
        load(),
        tool("sandbox_run", json!({"runtime":"python","entrypoint":"data.py","files":{"data.py":"open('saved.csv','w').write('value')\n"},"output_files":["saved.csv","chart.png"]})),
        json!({"fixture_workspace_next":"workspace_edit","fixture_workspace_files":{"other.py":"pass\n"}}),
        json!({"fixture_workspace_next":"sandbox_run","fixture_project_arguments":{"runtime":"python","entrypoint":"data.py","output_files":["saved.csv","chart.png"]}})],true).await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Failed);
    let snapshot = invocation(&f, &session, &run, 3).await.result.unwrap();
    let work = f
        .sandbox
        .task_store()
        .unwrap()
        .list("user", &session)
        .unwrap();
    assert_eq!(work.len(), 1);
    assert_eq!(work[0].revision, snapshot["revision"].as_u64().unwrap());
    close(f).await;
}

#[tokio::test]
async fn partial_delivery_does_not_close_by_omitting_the_missing_file() {
    let f=fixture(vec![
        load(),
        tool("sandbox_run", json!({"runtime":"python","entrypoint":"data.py","files":{"data.py":"open('saved.csv','w').write('value')\n"},"output_files":["saved.csv","chart.png"]})),
        publish("saved.csv")],true).await;
    let (session, run) = start(&f).await;
    assert_eq!(terminal(&f, &run).await, RunState::Failed);
    let result = invocation(&f, &session, &run, 2).await.result.unwrap();
    assert_eq!(
        result["_host_requested_outputs"],
        json!(["saved.csv", "chart.png"])
    );
    let store = f.store.clone();
    let trace = tokio::task::spawn_blocking(move || store.trace_run(&run, 0, 1))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(trace["invocations"].as_array().unwrap().len(), 2);
    close(f).await;
}

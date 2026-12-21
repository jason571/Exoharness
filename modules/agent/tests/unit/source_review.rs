use super::*;

fn lookup(id: &str, q: &str) -> ToolCall {
    let mut c = proposal(id);
    c.arguments = json!({"query":q,"urls":["https://data.example/a"]});
    c
}
fn page(id: &str, body: &str) -> Receipt {
    let mut r = receipt(id, ReceiptState::Completed);
    r.result = json!({"_host_readable_result":{"reader":"read_execution_result","invocation_id":id,"run_id":"r"},
        "structuredContent":{"results":[{"url":"https://data.example/a","raw_content":body}]}});
    r
}
async fn execute(d: &mut Fixture, s: &mut EngineState) {
    assert_eq!(
        run(d, s, &policy(), "system", &BTreeSet::new(), &tools()).await,
        RunOutcome::Finished("done".into())
    );
}
#[tokio::test]
async fn partial_lookup_reports_gap_and_reuses_covered_subset_after_intervening_work() {
    let mut first = lookup("first", "metric");
    first.arguments["urls"] = json!(["https://data.example/a", "https://data.example/b"]);
    let mut d = Fixture::new(
        vec![
            completion(vec![first]),
            completion(vec![proposal("other")]),
            completion(vec![lookup("covered", "metric"), lookup("new", "other")]),
            completion(vec![]),
        ],
        vec![
            page("read", "metric 2019"),
            receipt("work", ReceiptState::Completed),
            page("different", "metric 2024"),
        ],
    );
    let mut s = state();
    execute(&mut d, &mut s).await;
    assert_eq!(
        d.calls,
        ["model-1-tool-0", "model-2-tool-0", "model-3-tool-1"]
    );
    assert_eq!(s.tool_calls, 3);
    assert!(
        d.requests[1].messages.iter().any(
            |m| matches!(m,Message::RuntimeData{text} if text.contains("\"evidence_gap\":true"))
        )
    );
    assert!(
        d.notices
            .iter()
            .any(|n| n["previous_invocation_id"] == "read")
    );
}
#[tokio::test]
async fn empty_search_does_not_count_as_evidence_and_duplicate_replan_is_billed() {
    let mut r = page("none", "");
    r.result["structuredContent"] =
        json!({"results":[],"failed_results":[{"url":"https://data.example/a"}]});
    let mut d = Fixture::new(
        vec![
            completion(vec![lookup("a", "q")]),
            completion(vec![lookup("b", "q")]),
            completion(vec![lookup("c", "distinct")]),
            completion(vec![]),
        ],
        vec![r, page("found", "actual")],
    );
    let mut s = state();
    execute(&mut d, &mut s).await;
    assert_eq!(d.calls.len(), 2);
    assert!(d.requests[1].messages.iter().any(
        |m| matches!(m,Message::RuntimeData{text} if text.contains("\"successful_reads\":0"))
    ));
    assert_eq!(s.source_reviews, 1);
    assert!(s.recovery_tokens > 0 && !s.recovery_active && s.review_pending.is_none());
}
#[tokio::test]
async fn changed_scope_keeps_new_facts_shares_exact_lines_and_preserves_receipts() {
    let shared = "verified source statement ".repeat(24);
    let mut d = Fixture::new(
        vec![
            completion(vec![lookup("a", "old")]),
            completion(vec![lookup("b", "new")]),
            completion(vec![]),
        ],
        vec![
            page("r1", &format!("{shared}\nfirst fact")),
            page("r2", &format!("{shared}\nsecond fact")),
        ],
    );
    let mut s = state();
    execute(&mut d, &mut s).await;
    let text = serde_json::to_string(&d.requests[2]).unwrap();
    for (index, expected) in [(1, false), (2, true)] {
        assert!(d.requests[index].messages.iter().any(|m| matches!(m,
            Message::RuntimeData{text} if serde_json::from_str::<serde_json::Value>(text)
                .is_ok_and(|v| v["host_evidence_review"]["repeated_source"] == expected))));
    }
    assert_eq!(d.calls.len(), 2);
    assert!(text.contains("first fact") && text.contains("second fact"));
    assert_eq!(text.matches(&shared).count(), 1);
    assert_eq!(
        serde_json::to_string(&s.entries)
            .unwrap()
            .matches(&shared)
            .count(),
        2
    );
}
#[tokio::test]
async fn no_cross_page_or_unmarked_suppression() {
    let mut a = lookup("a", "x");
    a.arguments["page"] = json!(2);
    let mut b = lookup("b", "x");
    b.arguments["page"] = json!(3);
    let mut d = Fixture::new(
        vec![
            completion(vec![lookup("c", "x"), lookup("d", "x"), a, b]),
            completion(vec![]),
        ],
        vec![
            receipt("ordinary", ReceiptState::Completed),
            page("r", "x"),
            page("r2", "x"),
            page("r3", "x"),
        ],
    );
    execute(&mut d, &mut state()).await;
    assert_eq!(d.calls.len(), 4);
}

#[tokio::test]
async fn repeated_search_preserves_missing_keys_in_the_billed_correction() {
    let mut s = state();
    s.entries[0] = JournalEntry::User("annual revenue 2019 to 2021".into());
    let mut d = Fixture::new(
        vec![
            completion(vec![lookup("a", "series")]),
            completion(vec![lookup("b", "series")]),
            completion(vec![lookup("c", "older rows")]),
            completion(vec![]),
        ],
        vec![page("part", "2020,25\n2021,30"), page("earlier", "2019,21")],
    );
    execute(&mut d, &mut s).await;
    assert_eq!(d.calls.len(), 2);
    assert!(d.requests[2].messages.iter().any(
        |m| matches!(m, Message::RuntimeData{text} if text.contains("\"missing_years\":[2019]"))
    ));
    assert!(d.requests[3].messages.iter().any(
        |m| matches!(m, Message::RuntimeData{text} if text.contains("\"evidence_gap\":false"))
    ));
    assert!(s.recovery_tokens > 0);
}

#[tokio::test]
async fn published_script_after_skill_reload_reuses_only_the_unchanged_revision() {
    for change in [
        "same",
        "revision",
        "output",
        "entrypoint",
        "edit",
        "turn",
        "unverified",
    ] {
        let mut s = state();
        s.successful_executions = 1;
        let mut result = json!({"_host_execution":true,"_host_publication_complete":true,
            "execution":{"status":"completed"},"workspace_id":"w","revision":3,
            "artifacts":[{"filename":"out.png"},{"filename":"out.csv"}]});
        s.entries.push(JournalEntry::ToolExchange{tool:"sandbox_run".into(),invocation_id:"first".into(),
            arguments:json!({"runtime":"python","entrypoint":"build.py","files":{"build.py":"..."},"output_files":["out.png","out.csv"]}),result:result.clone()});
        result["_host_workflow"] = json!({"version":1,"capability":"publication:w","directive":{"status":"complete","context_scope":"checkpoint"},"tools":[],"provider_tools":[]});
        if change != "unverified" {
            s.entries.push(JournalEntry::Checkpoint {
                invocation_id: "first".into(),
                reference: "urn:first".into(),
                summary: result,
            });
        }
        s.entries.push(JournalEntry::ToolExchange{tool:"read_skill".into(),invocation_id:"select".into(),
            arguments:json!({"id":"tables"}),result:json!({"already_loaded":true,"tool_selection":{"executed":false,"loaded":["sandbox_run"]}})});
        let mut c = proposal("again");
        c.name = "sandbox_run".into();
        c.arguments = json!({"workspace_id":"w","expected_revision":3,"runtime":"python","entrypoint":"build.py","output_files":["out.png","out.csv"]});
        match change {
            "revision" => c.arguments["expected_revision"] = json!(4),
            "output" => c.arguments["output_files"] = json!(["new.pdf"]),
            "entrypoint" => c.arguments["entrypoint"] = json!("second.py"),
            "turn" => s.entries.push(JournalEntry::User("run it again".into())),
            "edit" => s.entries.push(JournalEntry::ToolExchange {
                tool: "workspace_edit".into(),
                invocation_id: "edit".into(),
                arguments: json!({}),
                result: json!({"workspace_id":"w","revision":4}),
            }),
            _ => {}
        }
        let mut d = Fixture::new(
            vec![completion(vec![c]), completion(vec![])],
            vec![receipt("new", ReceiptState::Completed)],
        );
        let mut catalog = tools();
        catalog[0].name = "sandbox_run".into();
        assert_eq!(
            run(
                &mut d,
                &mut s,
                &policy(),
                "system",
                &BTreeSet::new(),
                &catalog
            )
            .await,
            RunOutcome::Finished("done".into()),
            "{change}"
        );
        assert_eq!(d.calls.len(), usize::from(change != "same"), "{change}");
        if change == "same" {
            assert!(s.publication_reviewed && s.recovery_tokens > 0);
            assert_eq!(d.notices[0]["reason"], "already_published_revision");
            for req in d.requests {
                assert!(req.messages.iter().any(|m| matches!(m,Message::RuntimeData{text} if text.contains("host_completed_step"))));
            }
        }
    }
}

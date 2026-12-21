use super::*;

fn journal(status: &str) -> Vec<JournalEntry> {
    vec![
        JournalEntry::User("Generate a chart and its CSV.".into()),
        JournalEntry::ToolExchange {
            invocation_id: "saved".into(),
            tool: "producer".into(),
            arguments: json!({}),
            result: json!({}),
        },
        JournalEntry::Checkpoint {
            invocation_id: "saved".into(),
            reference: "urn:saved".into(),
            summary: json!({
                "artifacts":[{"id":"file-1","filename":"chart.png","kind":"image"}],
                "_host_workflow":{"version":1,"capability":"producer:1","revision":1,
                    "directive":{"version":1,"context_scope":"checkpoint","status":status},"tools":[],"provider_tools":[]}
            }),
        },
    ]
}

#[test]
fn completed_phase_exposes_committed_files_and_repeats_only_the_original_short_goal() {
    let entries = journal("complete");
    let saved = entries.clone();
    let Message::RuntimeData { text } = guidance(&entries).unwrap() else {
        panic!("runtime data required")
    };
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        value["host_completed_step"]["published_files"][0]["filename"],
        "chart.png"
    );
    assert_eq!(
        value["original_user_request"],
        "Generate a chart and its CSV."
    );
    assert!(
        value["guidance"]
            .as_str()
            .unwrap()
            .contains("does not prove")
    );
    assert_eq!(entries, saved);
}

#[test]
fn required_stages_new_turns_explicit_reselection_and_raw_provider_claims_are_not_finished() {
    assert!(guidance(&journal("required")).is_none());
    let mut e = journal("complete");
    e.push(JournalEntry::User("Also create another output.".into()));
    assert!(guidance(&e).is_none());
    let mut e = journal("complete");
    e.push(JournalEntry::ToolExchange {
        invocation_id: "select-new".into(),
        tool: "activate_tools".into(),
        arguments: json!({}),
        result: json!({}),
    });
    assert!(guidance(&e).is_none());
    let mut e = journal("complete");
    e.pop();
    assert!(guidance(&e).is_none());
}

#[test]
fn successful_evidence_review_preserves_explicit_scope_without_a_fixed_step_limit() {
    let mut entries = vec![JournalEntry::User("根据指定时间范围生成图表。".into())];
    for id in ["read-1", "read-2"] {
        entries.push(JournalEntry::ToolExchange{invocation_id:id.into(),tool:"read".into(),arguments:json!({}),
            result:json!({"_host_readable_result":{"reader":"read_execution_result","run_id":"run","invocation_id":id}})});
    }
    let Message::RuntimeData { text } = guidance(&entries).unwrap() else {
        panic!("runtime context required")
    };
    let data: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(data["host_evidence_review"]["successful_reads"], 2);
    assert!(
        data["guidance"]
            .as_str()
            .unwrap()
            .contains("资料尚未公布不是工具故障")
    );
    entries.push(JournalEntry::User("A new task".into()));
    assert!(guidance(&entries).is_none());
}

fn source(id: &str, args: Value, data: Value) -> JournalEntry {
    JournalEntry::ToolExchange {
        invocation_id: id.into(),
        tool: "source".into(),
        arguments: args,
        result: json!({"_host_readable_result":{"reader":"read_execution_result","run_id":"run","invocation_id":id},"structuredContent":data}),
    }
}
fn review(entries: &[JournalEntry]) -> Value {
    let Some(Message::RuntimeData { text }) = guidance(entries) else {
        return Value::Null;
    };
    serde_json::from_str::<Value>(&text).unwrap()["host_evidence_review"].clone()
}

#[test]
fn incomplete_search_survives_selection_and_closes_on_new_evidence() {
    let mut entries = vec![
        JournalEntry::User("逐年列出 2019–2024 年发电量".into()),
        source(
            "first",
            json!({"query":"output"}),
            json!({"results":[{"url":"https://example.org/table","content":"2019, 2020, 2021\n| 2021: | 23,745.848 |\n| 2022: | 26,059.709 |\n| 2023: | 27,825.886 |\n| 2024: | 29,380.991 |"}]}),
        ),
    ];
    for tool in [
        "activate_tools",
        "search_capabilities",
        "read_skill",
        "read_execution_result",
    ] {
        entries.push(JournalEntry::ToolExchange {
            invocation_id: tool.into(),
            tool: tool.into(),
            arguments: json!({}),
            result: json!({}),
        });
        assert_eq!(review(&entries)["missing_years"], json!([2019, 2020]));
    }
    entries.push(source("fill",json!({"query":"older"}),json!({"results":[{"url":"https://example.org/table","raw_content":"year,data 2019-01-01,71.1 2020-01-01,80.4"}]})));
    assert_eq!(review(&entries)["evidence_gap"], false);
    entries.push(JournalEntry::User("new request".into()));
    assert!(review(&entries).is_null());
}

#[test]
fn failed_only_and_malformed_batches_preserve_successes_and_target_missing_positions() {
    let mut entries = vec![
        JournalEntry::User("extract".into()),
        source(
            "first",
            json!({"urls":["a","b","c","d"]}),
            json!({"results":[
                {"url":"a","content":"404 Not Found explained by the author"},
                {"url":"b","content":"# Access Denied\nno access"},
                {"url":"c","status_code":"404","snippet":"text"},
                {"url":null,"content":"no url"}
            ]}),
        ),
    ];
    assert_eq!(review(&entries)["usable_rows"], 1);
    assert_eq!(review(&entries)["missing_url_indices"], json!([1, 2, 3]));
    entries.push(source(
        "second",
        json!({"urls":["b"]}),
        json!({"failed_results":[{"url":"b"}]}),
    ));
    let v = review(&entries);
    assert_eq!(v["evidence_gap"], true);
    assert_eq!(v["successful_reads"], 1);
    assert_eq!(v["missing_url_indices"], json!([0]));
}

#[test]
#[ignore = "requires sanitized public retrieval receipts"]
fn recorded_partial_and_full_series() {
    let data: Value = serde_json::from_slice(
        &std::fs::read(std::env::var("EXOHARNESS_PUBLIC_ROWS").unwrap()).unwrap(),
    )
    .unwrap();
    for (case, missing) in [("chart9", json!([2019, 2020])), ("chart12", Value::Null)] {
        let rows = data[case].as_array().unwrap();
        let mut entries = vec![JournalEntry::User(rows[0].as_str().unwrap().into())];
        for (i, row) in rows[1..].iter().enumerate() {
            entries.push(source(&i.to_string(), row[1].clone(), row[2].clone()));
            eprintln!("{case} {i} {}", review(&entries));
        }
        assert_eq!(review(&entries)["missing_years"], missing);
        assert_eq!(review(&entries)["evidence_gap"], !missing.is_null());
    }
}

#[test]
fn headings_quarterly_rows_and_unmarked_data_do_not_fill_annual_gaps() {
    let mut entries = vec![JournalEntry::User("2020年至2022年每年营收".into())];
    let mut wrong = source(
        "x",
        json!({"query":"all"}),
        json!({"results":[{"url":"a","content":"2020,15\n2021,52\n2022,64"}]}),
    );
    if let JournalEntry::ToolExchange { result, .. } = &mut wrong {
        result["_host_readable_result"]["invocation_id"] = json!("another");
    }
    entries.push(wrong);
    entries.push(source("ranges",json!({"query":"range"}),json!({"results":[
        {"url":"a","content":"| 2020 | 2021 | 2022 |\n2021-01-01,15.2 2021-04-01,15.7\n发布于2022: 9"},
        {"url":"b","content":"2020: N/A\n2021: -\n2022: 0"}
    ]})));
    assert_eq!(review(&entries)["missing_years"], json!([2020, 2021]));
    for text in [
        "what changed in 2020-2022?",
        "annual report 2020-01-01 to 2022-01-01",
        "annual rainfall 1800-2022",
    ] {
        entries[0] = JournalEntry::User(text.into());
        assert!(review(&entries)["missing_years"].is_null());
    }
}

#[test]
fn only_committed_publication_survives_selection_and_yields_to_real_new_research() {
    let mut entries = journal("complete");
    let JournalEntry::Checkpoint { summary, .. } = &mut entries[2] else {
        panic!()
    };
    summary["_host_execution"] = json!(true);
    summary["_host_publication_complete"] = json!(true);
    for tool in ["read_execution_result", "activate_tools", "read_skill"] {
        entries.push(JournalEntry::ToolExchange {
            invocation_id: tool.into(),
            tool: tool.into(),
            arguments: json!({}),
            result: json!({"tool_selection":{"executed":false,"loaded":["sandbox_run"]}}),
        });
        assert!(
            matches!(guidance(&entries),Some(Message::RuntimeData{text}) if text.contains("host_completed_step") && text.contains("chart.png"))
        );
    }
    entries.push(source(
        "other",
        json!({"query":"followup"}),
        json!({"results":[]}),
    ));
    assert_eq!(review(&entries)["evidence_gap"], true);
}

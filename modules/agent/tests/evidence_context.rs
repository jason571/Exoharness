use exoharness_agent::project_request;
use exoharness_contracts::{
    execution::{READABLE_RESULT, RESULT_READER, RESULT_REFERENCES},
    model::Message,
};
use exoharness_core::context::JournalEntry;
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn exchange(id: &str, mut result: Value, readable: bool) -> JournalEntry {
    if readable {
        result[READABLE_RESULT] =
            json!({"reader":RESULT_READER,"run_id":"run-1","invocation_id":id});
    }
    JournalEntry::ToolExchange {
        invocation_id: id.into(),
        tool: "generic_read".into(),
        arguments: json!({"query":"question"}),
        result,
    }
}
fn receipts(entries: &[JournalEntry]) -> Vec<Value> {
    project_request("system", entries, &BTreeSet::new(), vec![], 2048)
        .unwrap()
        .messages
        .into_iter()
        .filter_map(|m| {
            if let Message::ToolResult { content, .. } = m {
                Some(serde_json::from_str(&content).unwrap())
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn older_readonly_strings_have_exact_resolvable_pointers_and_latest_read_stays_complete() {
    let original = json!({"structuredContent":{"a/b~c":"完整原文🙂\n".repeat(800),"rows":[["甲",10],["乙",20]],"url":"https://example.org","title":"Title"}});
    let entries = vec![
        exchange("old", original.clone(), true),
        exchange("latest", json!({"body":"最新证据".repeat(1000)}), true),
    ];
    let saved = entries.clone();
    let projected = receipts(&entries);
    let refs = &projected[0][RESULT_REFERENCES];
    assert_eq!(refs["reader"], RESULT_READER);
    assert_eq!(
        refs["arguments"],
        json!({"run_id":"run-1","invocation_id":"old"})
    );
    let pointer = "/structuredContent/a~1b~0c";
    assert_eq!(
        refs["strings"][pointer],
        original
            .pointer(pointer)
            .unwrap()
            .as_str()
            .unwrap()
            .chars()
            .count()
    );
    assert!(
        projected[0]
            .pointer(pointer)
            .unwrap()
            .as_str()
            .unwrap()
            .contains("persisted_result_reference")
    );
    assert_eq!(
        projected[0]["structuredContent"]["rows"],
        original["structuredContent"]["rows"]
    );
    assert_eq!(
        projected[0]["structuredContent"]["url"],
        original["structuredContent"]["url"]
    );
    assert_eq!(projected[1]["body"], "最新证据".repeat(1000));
    assert_eq!(entries, saved);
    assert!(exoharness_agent::requires_result_reader(&entries));
    assert!(!exoharness_agent::requires_result_reader(&entries[..1]));
}

#[test]
fn unmarked_failed_and_latest_receipts_keep_their_complete_strings() {
    let text = "exact code table or data\n".repeat(500);
    let entries = vec![
        exchange("unmarked", json!({"body":text}), false),
        exchange("failed", json!({"body":text,"isError":true}), true),
        exchange("latest", json!({"body":text}), true),
    ];
    for projected in receipts(&entries) {
        assert_eq!(projected["body"], text);
        assert!(projected.get(RESULT_REFERENCES).is_none());
    }
}

#[test]
fn deduplicated_content_indices_never_point_to_a_different_original_string() {
    let structured = json!({"body":"body".repeat(1000)});
    let original = json!({"structuredContent":structured,"content":[{"type":"text","text":structured.to_string()},{"type":"text","text":"separate".repeat(1000)}]});
    let projected = receipts(&[
        exchange("old", original, true),
        exchange("latest", json!({}), true),
    ]);
    assert_eq!(projected[0]["content"][0]["text"], "separate".repeat(1000));
    assert!(
        projected[0][RESULT_REFERENCES]["strings"]
            .get("/content/0/text")
            .is_none()
    );
    assert!(
        projected[0][RESULT_REFERENCES]["strings"]
            .get("/structuredContent/body")
            .is_some()
    );
}

#[test]
fn long_research_history_keeps_one_full_body_and_resolvable_originals_without_touching_inputs() {
    let entries: Vec<_> = (0..120)
        .map(|index| {
            let body = format!("source-{index}: ") + &"完整记录🙂\n".repeat(4000);
            exchange(
                &format!("read-{index}"),
                json!({"body":body,"rows":[["甲",index]],"source_id":index}),
                true,
            )
        })
        .collect();
    let projected = receipts(&entries);
    assert_eq!(projected.len(), 120);
    for (index, value) in projected.iter().enumerate() {
        let JournalEntry::ToolExchange {
            invocation_id,
            arguments,
            result,
            ..
        } = &entries[index]
        else {
            unreachable!()
        };
        assert_eq!(arguments, &json!({"query":"question"}));
        assert_eq!(value["rows"], result["rows"]);
        if index == 119 {
            assert_eq!(value["body"], result["body"]);
        } else {
            assert_eq!(
                value[RESULT_REFERENCES]["arguments"]["invocation_id"],
                invocation_id.as_str()
            );
            let expected = result.pointer("/body").unwrap().as_str().unwrap();
            assert_eq!(
                value[RESULT_REFERENCES]["strings"]["/body"],
                expected.chars().count()
            );
            assert_eq!(value["body"], "[[persisted_result_reference:/body]]");
            assert!(expected.starts_with(&format!("source-{index}: ")));
        }
    }
}

#[test]
fn strings_with_pointers_outside_the_reader_schema_remain_complete() {
    let key = "key".repeat(1400);
    let body = "exact original body".repeat(500);
    let mut original = json!({});
    original[&key] = json!(body);
    let projected = receipts(&[
        exchange("old", original, true),
        exchange("latest", json!({}), true),
    ]);
    assert_eq!(projected[0][&key], body);
    assert!(projected[0].get(RESULT_REFERENCES).is_none());
}

#[test]
fn medium_passages_compact_only_in_older_retrievable_pages() {
    let rows: Vec<_> = (0..16)
        .map(|i| json!({"rank":i,"title":"title","excerpt":"资料".repeat(400)}))
        .collect();
    let page = json!({"rows":rows});
    let entries = vec![
        exchange("a", page.clone(), true),
        exchange("b", page.clone(), true),
    ];
    let projected = receipts(&entries);
    assert_eq!(projected[1]["rows"], page["rows"]);
    assert_eq!(projected[0]["rows"][5]["rank"], 5);
    assert_eq!(projected[0]["rows"][5]["title"], "title");
    assert_eq!(
        projected[0][RESULT_REFERENCES]["strings"]["/rows/5/excerpt"],
        800
    );
    assert_eq!(
        projected[0][RESULT_REFERENCES]["strings"]
            .as_object()
            .unwrap()
            .len(),
        16
    );
    assert!(projected[0].to_string().len() < page.to_string().len() / 2);
    let mut unmarked = entries;
    unmarked[0] = exchange("a", page.clone(), false);
    assert_eq!(receipts(&unmarked)[0], page);
}

#[test]
fn two_short_research_sources_stay_visible_without_an_extra_reader_round_trip() {
    let entries = vec![
        exchange("doc", json!({"body":"a".repeat(2211)}), true),
        exchange("readme", json!({"body":"b".repeat(1888)}), true),
    ];
    assert!(!exoharness_agent::requires_result_reader(&entries));
    assert_eq!(receipts(&entries)[0]["body"], "a".repeat(2211));
    let mut longer = entries.clone();
    longer.push(exchange("third", json!({"body":"c"}), true));
    assert!(exoharness_agent::requires_result_reader(&longer));
}

#[test]
fn repeated_evidence_ranges_preserve_new_text_source_identity_and_call_pairs() {
    let read = |id: &str, source: &str, offset: u64, text: &str| JournalEntry::ToolExchange {
        invocation_id: id.into(),
        tool: RESULT_READER.into(),
        arguments: json!({"run_id":"r","invocation_id":source,"pointer":"/body","offset":offset}),
        result: json!({"run_id":"r","invocation_id":source,"pointer":"/body","offset":offset,"content":text}),
    };
    let entries = vec![
        read("first", "page", 0, "甲🙂乙丙丁"),
        read("dup", "page", 1, "🙂乙"),
        read("more", "page", 3, "丙丁戊"),
        read("other", "second", 1, "🙂乙"),
        read("different", "page", 1, "不同"),
        JournalEntry::User("new".into()),
        read("again", "page", 1, "🙂乙"),
    ];
    let saved = entries.clone();
    let got = receipts(&entries);
    assert_eq!(got.len(), 6);
    assert_eq!(got[1]["visible_range"]["in_call"], "first");
    assert!(got[1].get("content").is_none());
    for (i, text) in [
        (0, "甲🙂乙丙丁"),
        (2, "丙丁戊"),
        (3, "🙂乙"),
        (4, "不同"),
        (5, "🙂乙"),
    ] {
        assert_eq!(got[i]["content"], text);
    }
    assert_eq!(entries, saved);
}

#[test]
fn long_markdown_excerpts_keep_an_exact_reader_pointer_and_full_durable_text() {
    let body=(0..80).map(|i|format!("## Section {i}\nThis is the exact evidence for section {i}. The remaining facts stay available through the original pointer.\n")).collect::<String>();
    let input = json!({"structuredContent":{"results":[{"url":"https://data.example/guide","raw_content":body}]}});
    let entries = vec![exchange("saved", input.clone(), true)];
    let projected = &receipts(&entries)[0];
    let key = "/structuredContent/results/0/raw_content";
    assert!(exoharness_agent::requires_result_reader(&entries));
    assert_eq!(
        projected[RESULT_REFERENCES]["strings"][key],
        body.chars().count()
    );
    let lines = projected["_host_page_excerpts"][key].as_array().unwrap();
    assert!(!lines.is_empty());
    assert!(lines.iter().all(|line| body.lines().any(|s| line == s)));
    assert!(projected.to_string().len() < body.len() / 2);
    assert_eq!(
        receipts(&[exchange("plain", input.clone(), false)])[0],
        input
    );
    let JournalEntry::ToolExchange { result, .. } = &entries[0] else {
        panic!()
    };
    assert_eq!(result.pointer(key).unwrap(), &body);
}

#[test]
fn final_publication_defers_consumed_passages_but_keeps_their_origin_and_delivery() {
    let data = "previously read search evidence ".repeat(500);
    let mut entries = vec![exchange(
        "web",
        json!({"url":"https://data.example/report","content":data}),
        true,
    )];
    assert_eq!(receipts(&entries)[0]["content"], data);
    entries.push(JournalEntry::ToolExchange{invocation_id:"pub".into(),tool:"sandbox_run".into(),arguments:json!({}),result:json!({"_host_publication_complete":true,"published_tables":[{"filename":"data.csv","text":"year,value\n2024,29.185"}]})});
    let projected = receipts(&entries);
    assert_eq!(projected[0]["url"], "https://data.example/report");
    assert_eq!(
        projected[0][RESULT_REFERENCES]["strings"]["/content"],
        data.chars().count()
    );
    assert_eq!(
        projected[1]["published_tables"][0]["text"],
        "year,value\n2024,29.185"
    );
    assert!(exoharness_agent::requires_result_reader(&entries));
    entries.push(JournalEntry::User("new question".into()));
    assert_eq!(receipts(&entries)[0]["content"], data);
}

//! Explicit private Trace replay. No model request, tool dispatch or GPU work.
use super::*;
use exoharness_contracts::model::{ChatRequest, Message};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[test]
#[ignore = "requires an explicitly exported private read-only evidence Trace"]
fn recorded_election_context_preserves_legacy_receipts_and_resolves_every_new_run_reference() {
    let path =
        std::env::var("EXOHARNESS_EVIDENCE_REPLAY").expect("explicit private Trace required");
    let trace: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let untouched = trace.clone();
    let provider = "mcp_server:global:_:tavily";
    let names: BTreeSet<String> = trace["tavily_annotations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|tool| tool["annotations"]["readOnlyHint"] == true)
        .map(|tool| {
            let raw = tool["name"].as_str().unwrap();
            let digest = format!("{:x}", Sha256::digest(format!("{provider}\0{raw}")));
            let label: String = raw
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .take(40)
                .collect();
            format!("mcp_{label}_{}", &digest[..16])
        })
        .collect();
    assert!(!names.is_empty());
    let records: BTreeMap<_, _> = trace["invocations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| (record["id"].as_str().unwrap(), record))
        .collect();
    let mut samples = Vec::new();
    let mut total_original = 0;
    let mut total_projected = 0;
    let mut total_references = 0;
    for sample in trace["requests"].as_array().unwrap() {
        let request: ChatRequest =
            serde_json::from_str(sample["manifest_json"].as_str().unwrap()).unwrap();
        let mut entries = Vec::new();
        for message in &request.messages {
            let Message::ToolResult { call_id, .. } = message else {
                continue;
            };
            let Some(record) = records.get(call_id.as_str()) else {
                continue;
            };
            let mut result: Value =
                serde_json::from_str(record["result_json"].as_str().unwrap()).unwrap();
            // Counterfactual NEW-Run metadata only. Current verified MCP hints
            // cannot retroactively change the historical frozen Run's grants.
            if record["capability_id"] == provider
                && record["outcome_status"] == "success"
                && names.contains(record["tool_name"].as_str().unwrap())
            {
                result[READABLE_RESULT] = json!({"reader":RESULT_READER,
                    "run_id":trace["run"]["id"],"invocation_id":call_id});
            }
            entries.push(JournalEntry::ToolExchange {
                invocation_id: call_id.clone(),
                tool: record["tool_name"].as_str().unwrap().into(),
                arguments: serde_json::from_str(record["arguments_json"].as_str().unwrap())
                    .unwrap(),
                result,
            });
        }
        let original_entries = entries.clone();
        let legacy: Vec<_> = entries
            .iter()
            .cloned()
            .map(|mut e| {
                if let JournalEntry::ToolExchange { result, .. } = &mut e {
                    result.as_object_mut().unwrap().remove(READABLE_RESULT);
                }
                e
            })
            .collect();
        let legacy_projection = Evidence::new(&legacy);
        let candidate = Evidence::new(&entries);
        let mut projected: ChatRequest =
            serde_json::from_value(serde_json::to_value(&request).unwrap()).unwrap();
        let mut references = 0;
        for message in &mut projected.messages {
            let Message::ToolResult {
                call_id, content, ..
            } = message
            else {
                continue;
            };
            let value: Value = serde_json::from_str(content).unwrap();
            assert_eq!(
                legacy_projection.project(value.clone(), call_id),
                value,
                "legacy receipt must remain complete"
            );
            let compact = candidate.project(value.clone(), call_id);
            if candidate.latest == Some(call_id.as_str()) {
                assert_eq!(compact, value);
            }
            if let Some(pointers) = compact[RESULT_REFERENCES]["strings"].as_object() {
                let original = candidate.originals[call_id.as_str()];
                for (pointer, count) in pointers {
                    let text = original.pointer(pointer).unwrap().as_str().unwrap();
                    assert_eq!(count.as_u64().unwrap(), text.chars().count() as u64);
                    assert_eq!(
                        compact.pointer(pointer).unwrap().as_str().unwrap(),
                        format!("[[persisted_result_reference:{pointer}]]")
                    );
                    references += 1;
                }
            }
            *content = compact.to_string();
        }
        assert_eq!(entries, original_entries);
        assert_eq!(request.messages.len(), projected.messages.len());
        for (before, after) in request.messages.iter().zip(&projected.messages) {
            match (before, after) {
                (
                    Message::ToolResult {
                        call_id: old,
                        is_error: old_error,
                        ..
                    },
                    Message::ToolResult {
                        call_id: new,
                        is_error: new_error,
                        ..
                    },
                ) => assert_eq!((old, old_error), (new, new_error)),
                _ => assert_eq!(
                    before, after,
                    "inputs, instructions and call arguments must stay exact"
                ),
            }
        }
        total_original += serde_json::to_vec(&request).unwrap().len();
        total_projected += serde_json::to_vec(&projected).unwrap().len();
        total_references += references;
        samples.push(json!({"request":sample["sequence"],"references_verified":references,"legacy_unchanged":true,"latest_read_complete":true,"arguments_unchanged":true}));
    }
    assert_eq!(trace, untouched);
    assert_eq!(samples.len(), 16);
    assert!(total_references > 0);
    assert!(
        total_projected < total_original,
        "replay must actually remove repeated full strings"
    );
    if let Ok(report) = std::env::var("EXOHARNESS_EVIDENCE_REPLAY_REPORT") {
        std::fs::write(
            report,
            serde_json::to_vec_pretty(&json!({
                "mode":"counterfactual new-Run projection; historical Run unchanged",
                "requests_checked":samples.len(),"references_verified":total_references,
                "smaller_projection_verified":true,"source_journal_unchanged":true,
                "real_model_called":false,"token_savings_measured":false,"samples":samples
            }))
            .unwrap(),
        )
        .unwrap();
    }
    println!(
        "PASS: {} recorded requests; {} exact original-string references; legacy receipts and all inputs unchanged; no model/tool execution or token-savings estimate.",
        samples.len(),
        total_references
    );
}

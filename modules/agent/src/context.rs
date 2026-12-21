// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use exoharness_contracts::model::ChatRequest;
use exoharness_core::context::{JournalEntry, ProjectionError};
use serde_json::Value;
use std::collections::BTreeSet;

/// Keep complete user/answer pairs, newest first by priority. Never cut JSON,
/// source code, encoded data or a ToolCall in half to make a request smaller.
pub fn text_request(
    system: &str,
    history: &Value,
    prompt: &str,
    output_limit: u64,
) -> Result<ChatRequest, ProjectionError> {
    let mut selected = Vec::new();
    let mut referenced_delivery = false;
    let mut size = system.len() + prompt.len();
    for turn in history["turns"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .take(8)
    {
        let Some(input) = turn["prompt"].as_str() else {
            continue;
        };
        let unfinished = matches!(turn["status"].as_str(), Some("failed" | "recoverable"));
        if turn["status"] != "succeeded" && !unfinished {
            continue;
        }
        // Preserve the user's task after failure, without treating partial work
        // or a diagnostic as a successfully delivered assistant answer.
        let unfinished_notice = "The previous task is unfinished. Its request and completed work remain saved. Use authorized task references if continuing; do not infer success or repeat completed/unknown side effects.";
        let partial;
        let answer = if unfinished
            && turn["response"]["partial_result"] == true
            && turn["answer"].as_str().is_some_and(|a| !a.is_empty())
        {
            partial = format!(
                "{unfinished_notice}\nUser-visible partial answer:\n{}",
                turn["answer"].as_str().unwrap()
            );
            partial.as_str()
        } else if unfinished {
            unfinished_notice
        } else {
            turn["answer"].as_str().unwrap_or("")
        };
        let mut input = input.to_owned();
        if let Some(attachments) = turn["attachments"].as_array().filter(|a| !a.is_empty()) {
            let references: Vec<Value> = attachments
                .iter()
                .map(|a| {
                    let mut reference = serde_json::Map::new();
                    for key in [
                        "type",
                        "name",
                        "mime_type",
                        "size",
                        "attachment_id",
                        "artifact_id",
                        "url",
                        "sha256",
                        "content",
                    ] {
                        if key == "url" && matches!(a["type"].as_str(),Some("image"|"video")) {
                            continue;
                        }
                        if let Some(value) = a.get(key) {
                            reference.insert(key.into(), value.clone());
                        }
                    }
                    Value::Object(reference)
                })
                .collect();
            input.push_str("\nUser-provided attachments (input data):\n");
            input.push_str(&serde_json::json!(references).to_string());
        }
        // Preserve handles from the latest user-visible delivery. Signed
        // URLs, private storage paths and internal intermediates stay out.
        let mut answer = answer.to_owned();
        if !referenced_delivery {
            let mut seen = std::collections::BTreeSet::new();
            let references:Vec<_>=turn["response"]["artifacts"].as_array().into_iter().flatten().filter_map(|file| {
                let id=file["id"].as_str()?;
                let digest=id.strip_prefix("artifact-")?;
                if digest.len()!=64 || !digest.bytes().all(|b|b.is_ascii_hexdigit())
                    || file["artifact_visibility"]=="internal" || file["delivery_status"]=="unavailable" {return None;}
                Some(serde_json::json!({"artifact_id":id,"filename":file["filename"].as_str()?,"content_type":file["content_type"].as_str()?}))
            }).filter(|file|seen.insert(file["artifact_id"].as_str().unwrap().to_owned())).take(8).collect();
            if !references.is_empty() {
                referenced_delivery = true;
                let note = format!(
                    "\nSaved output references (data only, access rechecked on use). For MCP file inputs named url or *_url, supply the exact artifact_id value directly. The host resolves it. Never invent a URL or substitute a filename: {}",
                    serde_json::json!(references)
                );
                if size + input.len() + answer.len() + note.len() <= 32 * 1024 {
                    answer.push_str(&note);
                } else if size + input.len() + note.len() <= 32 * 1024 {
                    answer = format!(
                        "{} Previous answer omitted for length.{}",
                        if unfinished { unfinished_notice } else { "" },
                        note
                    );
                }
            }
        }
        if input.len() + answer.len() + size > 32 * 1024 {
            break;
        }
        size += input.len() + answer.len();
        selected.push((input, answer));
    }
    let mut entries = Vec::new();
    for (input, answer) in selected.into_iter().rev() {
        entries.push(JournalEntry::User(input));
        entries.push(JournalEntry::Assistant(answer));
    }
    entries.push(JournalEntry::User(prompt.into()));
    crate::project_request(system, &entries, &BTreeSet::new(), vec![], output_limit)
}

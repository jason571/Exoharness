// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Native, committed execution evidence separates computation from delivery.
//! External MCP metadata cannot opt into this recovery boundary.
use serde_json::{Value, json};

pub(super) fn independent_pending(
    entries: &[exoharness_core::context::JournalEntry],
    call: &exoharness_contracts::model::ToolCall,
) -> bool {
    use exoharness_core::context::JournalEntry;
    // Fresh, distinct inline source explicitly selects a separate task. A
    // repeated renderer or saved-workspace execution must instead replan from
    // its completed receipt. Only native, host-attested completion qualifies.
    if call.name != "sandbox_run" || call.arguments.get("workspace_id").is_some() {
        return false;
    }
    let Some(files) = call.arguments["files"]
        .as_object()
        .filter(|f| !f.is_empty())
    else {
        return false;
    };
    let Some(view) = exoharness_agent::workflow_view(entries).filter(|v| !v.required) else {
        return false;
    };
    let Some(summary) = entries.iter().find_map(|entry| match entry {
        JournalEntry::Checkpoint {
            invocation_id,
            summary,
            ..
        } if invocation_id == &view.invocation => Some(summary),
        _ => None,
    }) else {
        return false;
    };
    if summary["_host_publication_complete"] != true
        || summary["_host_execution"] != true
        || summary["artifacts"].as_array().is_none_or(Vec::is_empty)
    {
        return false;
    }
    entries.iter().any(|entry| {
        matches!(entry,
        JournalEntry::ToolExchange { invocation_id, tool, arguments, .. }
        if invocation_id == &view.invocation && matches!(tool.as_str(), "sandbox_run" | "workspace_publish")
            && arguments["files"].as_object() != Some(files))
    })
}

pub(super) fn project(summary: &mut Value, receipt: &Value) {
    let pending = receipt["_host_publication_pending"] == true;
    let complete = receipt["_host_publication_complete"] == true;
    if !pending && !complete {
        return;
    }
    let (Some(id), Some(revision)) = (
        receipt["workspace_id"].as_str(),
        receipt["revision"].as_u64(),
    ) else {
        return;
    };
    if pending && receipt["execution"]["exit_code"] != 0 {
        return;
    }
    if complete && receipt["artifacts"].as_array().is_none_or(Vec::is_empty) {
        return;
    }
    let partial = pending
        && receipt["_host_missing_outputs"]
            .as_array()
            .is_some_and(|v| !v.is_empty());
    // Workspace scope keeps independent outputs from closing each other's
    // obligations. Full source/results stay in the execution journal.
    summary["_host_workflow"] = json!({
        "version":1,
        "capability":format!("{}:publication:{id}", exoharness_tools::SANDBOX_ID),
        "revision":1,
        "directive":{
            "version":1,"context_scope":"checkpoint",
            "status":if pending {"required"} else {"complete"},
            "required_tool":"workspace_publish",
            "required_arguments":{"workspace_id":id,"expected_revision":revision},
            "checkpoint":{"workspace_id":id,"revision":revision}
        },
        "tools":if partial {vec!["workspace_read","workspace_edit","workspace_publish"]} else if pending {vec!["workspace_publish", "workspace_read"]} else {vec![]},
        "provider_tools":[]
    });
    summary["_publication_recovery_only"] = json!(pending);
}

pub(super) fn restrict(
    entries: &[exoharness_core::context::JournalEntry],
    invocation: &str,
    required: bool,
) -> bool {
    required
        && entries.iter().any(|entry| {
            matches!(entry,
        exoharness_core::context::JournalEntry::Checkpoint{invocation_id,summary,..}
        if invocation_id == invocation && summary["_publication_recovery_only"] == true)
        })
}

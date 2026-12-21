// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Only a trusted before-execution schema receipt permits model correction.
use crate::{EngineState, Receipt, ReceiptState};
use exoharness_contracts::model::Message;
use exoharness_core::context::JournalEntry;
use serde_json::json;

pub(crate) fn guidance(state: &EngineState) -> Option<Message> {
    let (id, tool, result) = state.entries.iter().rev().find_map(|entry| match entry {
        JournalEntry::ToolExchange {
            invocation_id,
            tool,
            result,
            ..
        } => Some((invocation_id, tool, result)),
        _ => None,
    })?;
    if result["_host_input_rejection"] != 1 || result["code_executed"] != false {
        return None;
    }
    Some(Message::RuntimeData {
        text: json!({
            "host_input_repair":{"invocation_id":id,"tool":tool,"diagnostics":result["diagnostics"]},
            "guidance":"The preceding proposal was rejected before execution. Correct the fields identified by the schema paths. For alternative input modes, choose one complete valid mode and follow its declared description; changing unrelated source code cannot fix a mode conflict. Preserve authored inputs and completed results. Loading a needed authorized tool with mode=add is allowed; this diagnostic grants no new permissions. Do not resubmit unchanged invalid input."
        }).to_string(),
    })
}

pub(crate) fn admit(state: &mut EngineState, receipt: &Receipt) -> bool {
    if receipt.state != ReceiptState::RejectedBeforeExecution
        || receipt.performed_execution
        || receipt.result["_host_input_rejection"] != 1
        || receipt.result["code_executed"] != false
        || state.input_corrections >= 2
    {
        return false;
    }
    state.input_corrections += 1;
    true
}

pub(crate) fn rejected(state: &mut EngineState, tool: &str) {
    if !state.recovery_active {
        state.input_recovery_started = true;
    }
    state.input_recovery_targets.insert(tool.into());
}

pub(crate) fn completed(state: &mut EngineState, tool: &str, performed_execution: bool) {
    let mut resolved = state.input_recovery_targets.remove(tool);
    if performed_execution && !state.input_recovery_targets.is_empty() {
        // A different authorized interface can replace an unsubmitted invalid
        // call. Confirmed successful execution is progress; loading schemas or
        // inspecting local state alone does not settle an unrelated rejection.
        state.input_recovery_targets.clear();
        resolved = true;
    }
    if resolved
        && state.input_recovery_targets.is_empty()
        && state.input_recovery_started
        && state.unreported_requests == 0
    {
        // Only close the attributable input-repair episode. Usage, correction
        // counts and the Run-wide budget remain cumulative across episodes.
        state.recovery_active = false;
        state.input_recovery_started = false;
    }
}

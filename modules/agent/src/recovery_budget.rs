// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Run-wide, persisted recovery accounting; no unreported request is free.
use crate::{EnginePolicy, EngineState, StopReason};
use exoharness_contracts::model::{ChatRequest, ToolCall, Usage};
use exoharness_core::context::JournalEntry;

pub(super) fn initialize(state: &mut EngineState, policy: &EnginePolicy) {
    if state.recovery_token_limit == 0 {
        state.recovery_token_limit = policy.max_recovery_tokens;
    }
    state.recovery_token_limit = state.recovery_token_limit.min(policy.max_recovery_tokens);
    if !state.recovery_accounting_initialized {
        // Older checkpoints have no trustworthy attribution for past retries.
        if state.input_corrections > 0
            || state.service_recoveries > 0
            || state.sandbox_corrections > 0
        {
            state.recovery_active = true;
            state.recovery_tokens = state.recovery_token_limit;
        }
        state.recovery_accounting_initialized = true;
    }
}
pub(super) fn unchanged(state: &EngineState, call: &ToolCall) -> bool {
    if matches!(
        call.name.as_str(),
        "workspace_publish" | "workspace_edit" | "sandbox_run"
    ) && let Some(summary) = crate::workflow::partial_delivery(&state.entries)
    {
        let args = &call.arguments;
        if args["workspace_id"] != summary["workspace_id"] {
            return true;
        }
        if call.name == "sandbox_run" && args["entrypoint"] == summary["entrypoint"] {
            return true;
        }
        if call.name != "workspace_edit"
            && summary["_host_requested_outputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| {
                    args["output_files"]
                        .as_array()
                        .is_none_or(|a| !a.contains(v))
                })
        {
            return true;
        }
    }
    if call.name == "sandbox_run" {
        // Discovery and reads cannot repair the saved source. End the scan at
        // the last mutation of this workspace, never another user's turn.
        let a = &call.arguments;
        for e in state
            .entries
            .iter()
            .rev()
            .take_while(|e| !matches!(e, JournalEntry::User(_)))
        {
            let JournalEntry::ToolExchange {
                tool,
                arguments,
                result,
                ..
            } = e
            else {
                continue;
            };
            if result["code_executed"] == false && tool == &call.name {
                if result["_host_input_rejection"] == 1 && arguments == a {
                    return true;
                }
                if result["_host_service_unavailable"] == 1 {
                    return true;
                }
            }
            if result["_host_sandbox_failure"] == 1 && tool == &call.name {
                if a["workspace_id"].is_string() && result["workspace_id"] != a["workspace_id"] {
                    continue;
                }
                let same_source = if a["workspace_id"].is_string() {
                    a["files"]
                        .as_object()
                        .is_none_or(|files| files.is_empty() || a["files"] == arguments["files"])
                } else {
                    a["files"].is_object()
                        && a["files"] == arguments["files"]
                        && a["skill_id"] == arguments["skill_id"]
                };
                return same_source
                    && a["entrypoint"] == arguments["entrypoint"]
                    && a["runtime"] == arguments["runtime"]
                    && a["arguments"].as_array().map_or(&[][..], Vec::as_slice)
                        == arguments["arguments"]
                            .as_array()
                            .map_or(&[][..], Vec::as_slice);
            }
            if a["workspace_id"].is_string()
                && result["workspace_id"] == a["workspace_id"]
                && matches!(
                    tool.as_str(),
                    "workspace_edit" | "workspace_import" | "sandbox_run"
                )
                && result["isError"] != true
            {
                return false;
            }
        }
        return false;
    }
    let previous = state.entries.iter().rev().find_map(|entry| match entry {
        JournalEntry::ToolExchange {
            tool,
            arguments,
            result,
            ..
        } => Some((tool, arguments, result)),
        _ => None,
    });
    previous.is_some_and(|(tool, arguments, result)| {
        tool == &call.name
            && ((result["code_executed"] == false
                && (result["_host_service_unavailable"] == 1
                    || result["_host_input_rejection"] == 1 && arguments == &call.arguments))
                || (result["_host_sandbox_failure"] == 1
                    && call.arguments["workspace_id"].is_string()
                    && arguments.get("workspace_id").unwrap_or(&result["workspace_id"])
                        == &call.arguments["workspace_id"]
                    && arguments["entrypoint"] == call.arguments["entrypoint"]
                    && arguments["runtime"] == call.arguments["runtime"]
                    // A changed inline edit belongs to schema correction, not
                    // execution. The sandbox still requires a separate CAS edit.
                    && !call.arguments["files"].as_object().is_some_and(|files| {
                        files.iter().any(|(path, source)| {
                            source.is_string() && arguments["files"].get(path) != Some(source)
                        })
                    })))
    })
}
pub(super) fn reserve(
    state: &mut EngineState,
    request: &mut ChatRequest,
    output_cap_available: bool,
) -> Result<u64, StopReason> {
    if !state.recovery_active
        && state.review_pending.is_none()
        && crate::workflow::partial_delivery(&state.entries).is_none()
    {
        return Ok(0);
    }
    if !output_cap_available {
        return Err(StopReason::RecoveryTokenBudget);
    }
    // UTF-8 bytes conservatively bound input tokens for this text-only contract.
    // Reserve adapter overhead too; bytes/4 is not an exact tokenizer count.
    let input_bound = serde_json::to_vec(request)
        .map_err(|_| StopReason::InvalidProposal)?
        .len() as u64
        + 1024;
    let remaining = state
        .recovery_token_limit
        .saturating_sub(state.recovery_tokens);
    if remaining <= input_bound {
        return Err(StopReason::RecoveryTokenBudget);
    }
    request.output_token_limit = request.output_token_limit.min(remaining - input_bound);
    let reserved = input_bound.saturating_add(request.output_token_limit);
    state.recovery_tokens = state.recovery_tokens.saturating_add(reserved);
    Ok(reserved)
}
pub(super) fn settle(state: &mut EngineState, reserved: u64, usage: &Usage) {
    if reserved == 0 {
        return;
    }
    if let (Some(input), Some(output)) = (usage.input_tokens, usage.output_tokens) {
        state.recovery_tokens = state
            .recovery_tokens
            .saturating_sub(reserved)
            .saturating_add(input.saturating_add(output));
    }
}

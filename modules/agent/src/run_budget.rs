// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Provider usage is authoritative. Forecasts only guide admission and output limits.
use crate::{EnginePolicy, EngineState};
use exoharness_contracts::model::Message;
use serde_json::json;

pub(super) fn guidance(state: &EngineState, policy: &EnginePolicy) -> Option<Message> {
    let spent = state.reported_tokens;
    let limit = policy.max_reported_tokens;
    if policy.max_model_calls <= 1 || u128::from(spent) * 10 < u128::from(limit) {
        return None;
    }
    let remaining = limit.saturating_sub(spent);
    let requests_left = state
        .last_input_sample
        .and_then(|(input, _)| remaining.checked_div(input));
    let phase = if requests_left.is_some_and(|count| count <= 3)
        || u128::from(spent) * 3 >= u128::from(limit) * 2
    {
        "Prioritize completing and delivering confirmed work. Do not spend the remaining budget expanding background research or repeating completed checks. If an essential fact cannot be verified, clearly qualify or omit that claim rather than invent it. Never claim a file exists before a successful delivery receipt."
    } else if u128::from(spent) * 3 >= u128::from(limit) {
        "A substantial part of this Run budget is already used. If the task requests a generated output, move from background collection to authorized creation, validation and delivery using confirmed evidence. Further retrieval must resolve a concrete essential gap; an unverified newest reporting period can be labeled unavailable while using the latest confirmed period."
    } else {
        "Reserve most of the remaining Run budget for the requested execution, validation and delivery. Review whether existing evidence is sufficient before another background lookup. For a generated deliverable, a focused, dated and qualified result is preferable to exhaustive preparation with no file delivered."
    };
    Some(Message::RuntimeData {
        text: json!({
            "host_run_budget": {
                "reported_tokens_used": spent,
                "reported_token_limit": limit,
                "reported_tokens_remaining": limit.saturating_sub(spent),
                "estimated_full_inputs_remaining_at_last_size": requests_left,
                "model_requests_used": state.model_calls,
                "model_requests_remaining": policy.max_model_calls.saturating_sub(state.model_calls),
                "unreported_requests": state.unreported_requests,
                "usage_complete": state.unreported_requests == 0,
                "guidance": phase
            },
            "authority": "Host accounting guidance only. This does not change tool schemas, permissions, task requirements, retry limits or the Run budget. Reported remaining tokens do not predict the exact cost of the next request."
        }).to_string(),
    })
}

/// Estimate the next input from the same Run's latest provider measurement.
/// Scale down after compaction. Growth is bounded for admission because very
/// different content can have different token density. Never add this to usage.
pub(super) fn constrain(
    state: &EngineState,
    policy: &EnginePolicy,
    size: u64,
    request: &mut exoharness_contracts::model::ChatRequest,
) -> Option<serde_json::Value> {
    let remaining = policy
        .max_reported_tokens
        .saturating_sub(state.reported_tokens);
    let predicted = state
        .last_input_sample
        .filter(|(tokens, previous)| *tokens > 0 && *previous > 0)
        .map(|(tokens, previous)| {
            let projected = (u128::from(tokens) * u128::from(size)).div_ceil(u128::from(previous));
            projected.min(u128::from(tokens.saturating_mul(2))) as u64
        })
        .unwrap_or(0);
    let available = remaining.saturating_sub(predicted);
    if available == 0
        || (!policy.recovery_output_cap_available && available < request.output_token_limit)
    {
        return Some(
            json!({"type":"execution_exception","source":"run_budget","severity":"warning",
            "reason":"insufficient_forecast_budget","remaining_tokens":remaining,
            "estimated_input_tokens":predicted,"output_limit_supported":policy.recovery_output_cap_available,
            "model_request_submitted":false}),
        );
    }
    request.output_token_limit = request.output_token_limit.min(available);
    None
}

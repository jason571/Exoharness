// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use super::{ChatState, TaskAdmissionError, text_driver::TextDriver};
use crate::errors::storage;
use exoharness_agent::{EnginePolicy, EngineState, RunOutcome};
use exoharness_contracts::model::{ChatRequest, Message};
use exoharness_core::context::JournalEntry;
use exoharness_model_runtime::CancellationToken;
use serde_json::json;
use std::collections::BTreeSet;

pub(super) struct Work {
    pub owner: String,
    pub session: String,
    pub run: String,
    pub model: String,
    pub revision: u64,
    pub recovery_token_limit: u64,
    pub recovery_output_cap_available: bool,
    pub recovery_tokens_used: u64,
    pub request: ChatRequest,
    pub discovery_prompt: String,
    pub visual: Option<super::attachments::VisualTurn>,
    pub recall: super::history::Recall,
    pub catalog: Option<exoharness_tools::Catalog>,
}
pub(super) async fn launch(state: ChatState, work: Work) -> Result<(), TaskAdmissionError> {
    let Work {
        owner,
        session,
        run,
        model,
        revision,
        recovery_token_limit,
        recovery_output_cap_available,
        recovery_tokens_used,
        request,
        discovery_prompt,
        visual,
        recall,
        mut catalog,
    } = work;
    let cancel = CancellationToken::new();
    let tasks = state.tasks.clone();
    tasks
        .spawn(run.clone(), cancel.clone(), async move {
            if super::run_admission::start(&state, &owner, &session, &run, &cancel).await.is_err() {
                return;
            }
            let evidence = recall.load(&state.store, &state.runtime, &owner, &session, &request).await;
            let mut system = String::new();
            let entries:Vec<JournalEntry> = request
                .messages
                .into_iter()
                .filter_map(|message| match message {
                    Message::System { text } => {
                        system = text;
                        None
                    }
                    Message::User { text } => Some(JournalEntry::User(text)),
                    Message::Assistant { text, calls } if calls.is_empty() => {
                        Some(JournalEntry::Assistant(text))
                    }
                    _ => None,
                })
                .collect();
            let skill_candidates = catalog.as_ref().map(|catalog| catalog.skill_candidates(&discovery_prompt)).unwrap_or_default();
            system.push_str(&format!("\nCurrent UTC date supplied by the host for this Run: {}. Interpret 'current', 'latest' and relative dates against this date. A source's publication date and its data reference period must be distinguished; do not infer the current date from model training knowledge or a search result.", chrono::Utc::now().date_naive()));
            let mut engine = EngineState::new(entries, 3).expect("valid repeat limit");
            engine.history_evidence = evidence;
            engine.recovery_tokens = recovery_tokens_used;
            let mut initial_discovery = None;
            let execution_ready = catalog.is_some();
            if execution_ready {
                system.push_str("\nAssistant persona describes identity and style, not the complete tool inventory. A requested finished output is not satisfied by its draft, instructions or prompts. When a tool reports a problem, analyze its actual diagnostics and fix the cause before another proposal. Never repeat unchanged invalid input or retry an unavailable service by changing unrelated arguments. Keep internal exceptions, stack traces and guard messages in Trace; explain only the meaningful capability or permission limitation in the user's language. Before declaring an executable capability unavailable, query the authorized catalog; a tool absent from the currently loaded schemas may still be available through discovery. Do not substitute a different deliverable without the user's agreement.");
                system.push_str("\nPersona facts describe the assistant's own organization only. They are not evidence about a different named subject requested by the user. Ground that subject's identity and material claims in the user's brief, relevant session facts or authorized sources. Never transfer the persona's industry, hardware, product features or business claims to an unrelated subject. If material subject facts are missing and cannot be verified, ask one concise clarification before authoring the deliverable instead of inventing its identity. Preserve the requested subject throughout drafting and delivery. Preserve the requested deliverable, metric and units too. Missing source data does not authorize substituting another metric or adding unrequested file formats. If the required data cannot be verified, explain that gap instead of inventing a result or silently substituting another one.");
                system.push_str("\nRead the most relevant Skill first, in a standalone call. Wait for its entry tools before selecting additional schemas. Choose by requested workflow and data rather than file extension alone. For data analysis use a table or analysis Skill, not a poster or artwork Skill. For series use a single machine-readable table with observed dates and values. Directly use matching entry_tool, activation_names or candidate_tools. Skip searches and activations for tools already supplied. When adding a dependency use mode=add. Service IDs only scope discovery. Reuse authorized file IDs or URLs, never placeholders or guessed data.");
                system.push_str("\nWhen the user supplies a source URL, verify that exact source with a suitable authorized retrieval capability instead of repeated broad searches for similarly named projects. Use one focused extraction of the supplied page. Do not crawl a site for a single page or guess related paths. Prefer focused extraction or concise relevant excerpts when the retrieval schema supports them; a complete document is needed only when the task requires its full content. A successful source response is evidence: do not fetch equivalent language versions, raw/blob URL variants or differently worded queries merely to make the research exhaustive. Batch independent known sources in one call when the live schema supports it; do not guess source paths. Retrieve another source only for a concrete missing fact required by the requested output, and use already confirmed facts for everything else. Do not exhaustively map or fetch a source repository unless the user requested an exhaustive audit or the missing evidence requires it. Once enough verified facts are available, proceed to the requested execution rather than collecting more background material. Reading or searching is preparation, not the requested generated output.");
                system.push_str("\nFor an open-ended report, presentation or other generated deliverable that needs current information, plan a small evidence set before searching: the essential facts, their reference period and a few primary sources. Normally start with one focused query, three to five results and concise excerpts using supported live-schema options. Add another query for a concrete missing fact, not an equivalent search in another language. Prefer an official publication covering several required indicators over separate broad searches for each indicator. This is a planning default, not a ban on necessary verification or an exhaustive-research request. Search-result publication dates, forecast dates and reference periods are different: never label a forecast as an observed result. If the newest reporting period is not yet verifiably published, use a dated confirmed period only when the user did not require a specific period. An explicitly requested metric, unit or period must not be substituted: explain the unavailable data and finish with verified information rather than repeatedly rewriting equivalent queries to force a result. Unpublished facts are not a tool failure or missing permission. Search again only for a concrete material gap or conflicting fact, then create, validate and deliver the requested file. Keep enough of the Run budget for those execution steps; collecting more background is not progress toward a finished file.");
                if let Some(catalog) = catalog.as_mut() {
                    initial_discovery = Some(exoharness_agent::InitialDiscovery::new(
                        catalog.task_index(&discovery_prompt), skill_candidates,
                    ));
                }
            }
            let policy = EnginePolicy {
                max_model_calls: if execution_ready { 24 } else { 1 },
                max_tool_calls: if execution_ready { 48 } else { 1 },
                max_reported_tokens: if execution_ready { 300_000 } else { u64::MAX },
                max_recovery_tokens: recovery_token_limit,
                recovery_output_cap_available,
                max_context_bytes: 1024 * 1024,
                output_token_limit: request.output_token_limit,
                requires_execution: false,
            };
            let mut driver = TextDriver {
                state: state.clone(),
                owner: owner.clone(),
                session: session.clone(),
                run: run.clone(),
                model,
                visual,
                revision,
                cancel,
                response: json!({}),
                failure: None,
                failed_usage: None,
                model_correction: None,
                catalog,
                initial_discovery,
                tool_calls: Vec::new(),
                artifacts: Vec::new(),
            };
            let outcome = exoharness_agent::run(
                &mut driver,
                &mut engine,
                &policy,
                &system,
                &BTreeSet::new(),
                &[],
            )
            .await;
            if matches!(outcome, RunOutcome::Stopped(exoharness_agent::StopReason::ToolFailed))
                || !engine.input_recovery_targets.is_empty() && matches!(outcome, RunOutcome::Stopped(exoharness_agent::StopReason::InputRejected | exoharness_agent::StopReason::UnchangedCorrection | exoharness_agent::StopReason::RecoveryTokenBudget)) {
                let original_failure = driver.failure;
                let original_response = driver.response.clone();
                let final_answer = exoharness_agent::finalize_tool_failure(&mut driver, &mut engine, &policy).await;
                if final_answer.is_none() { driver.response = original_response; }
                let answer = final_answer.unwrap_or_else(|| {
                    let chinese=engine.entries.iter().rev().find_map(|e|if let JournalEntry::User(s)=e{Some(s.lines().next().unwrap_or(""))}else{None}).is_some_and(|s|s.chars().any(|c|('\u{4e00}'..='\u{9fff}').contains(&c)));
                    if chinese { "工具调用失败，未能完成本次任务。" }
                    else { "A tool call failed, so this task could not be completed." }.into()
                });
                driver.failure = original_failure;
                driver.response["answer"] = json!(answer);
                driver.response["proposed_calls"] = json!([]);
                driver.response["partial_result"] = json!(true);
            }
            // A completed invocation can still have a failed file transfer.
            // Keep its exact receipt in the journal and suppress unusable cards.
            let declared = driver.artifacts.len();
            driver.artifacts.retain(|file|file["delivery_status"]!="unavailable");
            let missing = declared - driver.artifacts.len();
            let delivery_failed = missing>0 && driver.artifacts.is_empty() && matches!(outcome, RunOutcome::Finished(_));
            if missing>0 && !delivery_failed {
                let (o,s,r)=(owner.clone(),session.clone(),run.clone());
                let payload=json!({"type":"execution_exception","severity":"warning",
                    "source":"artifact_delivery","reason":"file_transfer_unavailable","missing":missing,
                    "available":driver.artifacts.len(),"generation_resubmitted":false});
                let _=storage(state.store.clone(),move |store|store.chat_event(&o,&s,&r,payload)).await;
            }
            let error = match outcome {
                RunOutcome::Finished(_) if delivery_failed => {
                    driver.response["answer"]=json!("");
                    driver.response["text"]=json!("");
                    Some("文件生成步骤已结束，但文件未能保存到下载服务。生成记录已保留，无需重复生成。")
                }
                RunOutcome::Finished(_) => None,
                RunOutcome::Stopped(exoharness_agent::StopReason::ToolFailed) if engine.sandbox_corrections > 0 => Some("代码处理经自动纠正后仍未完成。已生成的文件和工作区已保留；请简化未完成的处理要求后继续，无需重新生成已有文件"),
                RunOutcome::Stopped(exoharness_agent::StopReason::ContextBudget) if !driver.artifacts.is_empty() => Some("文件已生成并保留，但暂时无法完成后续说明。你可以查看或下载下面的文件，无需重复生成"),
                RunOutcome::Stopped(exoharness_agent::StopReason::ContextBudget) => Some("本次任务的数据量过大，暂时无法继续处理。已完成内容已保留；请缩小未完成部分的范围后继续"),
                RunOutcome::Stopped(exoharness_agent::StopReason::RepeatedCall) => Some("暂时无法确认这项任务的最终结果。已取得的结果和任务记录已保留；请稍后查询现有任务状态，避免重复提交"),
                RunOutcome::Stopped(exoharness_agent::StopReason::MissingExecution) if engine.service_recoveries > 0 => Some("目前没有可用的技能或能力完成这项任务，暂时无法交付结果。如果你需要这项能力，请联系管理员为你开放相应的技能或能力。已完成内容已保留"),
                RunOutcome::Stopped(exoharness_agent::StopReason::MissingExecution) => Some("任务未完成：尚未取得实际执行或交付结果；输入与过程记录已保留"),
                RunOutcome::Stopped(exoharness_agent::StopReason::InputRejected) => Some(driver.failure.unwrap_or(if engine.entries.last().is_some_and(|entry| matches!(entry, exoharness_core::context::JournalEntry::ToolExchange{result,..} if result["_host_service_unavailable"] == 1)) {
                    "所需能力暂时不可用，暂时无法完成这项任务。已完成内容已保留，请稍后重试未完成的部分"
                } else {
                    "工具输入暂时无法处理，自动纠正次数已用尽。已完成内容已保留；请调整未完成步骤的输入后继续"
                })),
                RunOutcome::Stopped(_) => Some(
                    driver
                        .failure
                        .unwrap_or("执行已停止；输入和执行记录已保留，没有自动重试"),
                ),
            };
            let mut response = driver.response;
            if let Some(usage)=driver.failed_usage {engine.add_usage(&usage);}
            response["usage"] = json!({"input_tokens":engine.usage.input_tokens,"output_tokens":engine.usage.output_tokens,"total_tokens":engine.usage.input_tokens.zip(engine.usage.output_tokens).map(|(a,b)|a.saturating_add(b)),"cache_read_tokens":engine.usage.cache_read_tokens,"cache_write_tokens":engine.usage.cache_write_tokens});
            response["artifacts"] = json!(driver.artifacts);
            response["tool_calls"] = json!(driver.tool_calls);
            if engine.recovery_active {
                let (owner_copy,session_copy,run_copy)=(owner.clone(),session.clone(),run.clone());
                let budget=json!({"type":"execution_recovery_budget","charged_tokens":engine.recovery_tokens,"token_limit":engine.recovery_token_limit,
                    "model_calls":engine.model_calls,"input_corrections":engine.input_corrections,"service_recoveries":engine.service_recoveries,"sandbox_corrections":engine.sandbox_corrections,"read_loop_reviews":engine.read_loop_reviews.len()});
                let _=storage(state.store.clone(),move |s|s.chat_event(&owner_copy,&session_copy,&run_copy,budget)).await;
            }
            if let Some(diagnostic) = error {
                let permission_denied = matches!(driver.failure,Some(super::USER_POLICY_CHANGED | super::MCP_ACCESS_CHANGED))
                    || engine.entries.last().is_some_and(|entry|matches!(entry,JournalEntry::ToolExchange{result,..} if result["_host_authorization_denied"]==1));
                let unavailable = engine.entries.last().is_some_and(|entry|matches!(entry,JournalEntry::ToolExchange{result,..} if result["_host_service_unavailable"]==1));
                let reason = if !engine.input_recovery_targets.is_empty() && matches!(engine.blocked,Some(exoharness_agent::StopReason::RecoveryTokenBudget)) {Some(&exoharness_agent::StopReason::InputRejected)} else {engine.blocked.as_ref()};
                let code = if delivery_failed {"delivery_unavailable"} else {failure_notice_code(reason,permission_denied,response["model_error"]["kind"].as_str(),unavailable)};
                response["public_notice"]=crate::public_chat::notice(code);
                let (owner_copy,session_copy,run_copy)=(owner.clone(),session.clone(),run.clone());
                let mut payload=json!({"type":"execution_exception","severity":"error","source":"engine","recoverable":false,
                    "reason":engine.blocked,"diagnostic":diagnostic,"model_error":response.get("model_error"),"public_notice_code":code});
                if delivery_failed {
                    payload["reason"]=json!("file_transfer_unavailable");
                    payload["source"]=json!("artifact_delivery");
                    payload["missing"]=json!(missing);
                    payload["available"]=json!(0);
                }
                if matches!(engine.blocked, Some(exoharness_agent::StopReason::MissingExecution)) {
                    payload["missing_step"] = json!(if exoharness_agent::workflow_required(&engine.entries) { "workflow" } else { "execution" });
                }
                let _=storage(state.store.clone(),move |s|s.chat_event(&owner_copy,&session_copy,&run_copy,payload)).await;
            }
            let _ = storage(state.store, move |s| {
                s.finish_chat(&owner, &session, &run, response, error)
            })
            .await;
        })
        .await
}

fn failure_notice_code(
    reason: Option<&exoharness_agent::StopReason>,
    permission_denied: bool,
    model_error: Option<&str>,
    service_unavailable: bool,
) -> &'static str {
    use exoharness_agent::StopReason;
    if permission_denied {
        "capability_permission_required"
    } else if model_error == Some("OutputLimit") {
        "model_output_limit"
    } else if model_error.is_some() {
        "service_unavailable"
    } else {
        match reason {
            Some(StopReason::OutcomeUnknown | StopReason::RepeatedCall) => {
                "result_pending_verification"
            }
            Some(
                StopReason::ContextBudget
                | StopReason::TokenBudget
                | StopReason::ModelBudget
                | StopReason::ToolBudget
                | StopReason::RecoveryTokenBudget,
            ) => "execution_limit_reached",
            Some(StopReason::InputRejected) if service_unavailable => "service_unavailable",
            Some(
                StopReason::InputRejected
                | StopReason::UnchangedCorrection
                | StopReason::ToolFailed,
            ) => "tool_call_failed",
            _ => "capability_limited",
        }
    }
}
#[cfg(test)]
#[path = "../../tests/unit/worker_notices.rs"]
mod tests;

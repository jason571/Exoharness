// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! A Skill can declare an authorized, deterministic MCP action for form clients.
use super::{ChatState, TaskAdmissionError, run_admission, text_driver::TextDriver, tool_driver};
use crate::{
    errors::{ApiError, storage},
    public_chat,
};
use axum::http::StatusCode;
use exoharness_agent::{ReceiptState, StopReason};
use exoharness_contracts::{
    execution::{CapabilitySnapshot, RecoveryAction, RecoveryDecision, RunState},
    model::ToolCall,
};
use exoharness_model_runtime::CancellationToken;
use exoharness_storage_postgres::RegistryAccess;
use exoharness_tools::{Catalog, ToolRuntime};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    capability_id: String,
    tool: String,
}

fn unavailable() -> ApiError {
    ApiError(
        StatusCode::SERVICE_UNAVAILABLE,
        "workflow_unavailable",
        "任务服务暂不可用，请沿用原幂等键查询",
    )
}
fn forbidden() -> ApiError {
    ApiError(
        StatusCode::FORBIDDEN,
        "workflow_not_authorized",
        "助理未获此工作流所需的 Skill 或能力授权",
    )
}

pub(super) fn prepare(
    tools: &ToolRuntime,
    catalog: &mut Catalog,
    owner: &str,
    skill: &str,
    parameters: &Value,
) -> Result<(String, (String, i64, Vec<CapabilitySnapshot>)), ApiError> {
    if skill.is_empty()
        || !skill
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "invalid_workflow",
            "工作流编号格式无效",
        ));
    }
    let candidates = catalog
        .discover(&json!({"kind":"skill","query":skill}))
        .map_err(|_| unavailable())?;
    let mut exact = candidates["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["name"] == skill);
    let entry = exact.next().ok_or_else(forbidden)?;
    if exact.next().is_some() {
        return Err(forbidden());
    }
    let id = entry["id"].as_str().ok_or_else(unavailable)?;
    let revision = entry["revision"].as_i64().ok_or_else(unavailable)?;
    let package = tools
        .skills
        .package_snapshot(&RegistryAccess::User(owner.into()), id, revision)
        .map_err(|_| forbidden())?;
    let manifest: Manifest =
        serde_json::from_slice(package.files.get("references/external-run.json").ok_or(
            ApiError(
                StatusCode::NOT_FOUND,
                "workflow_unavailable",
                "此 Skill 没有登记结构化任务",
            ),
        )?)
        .map_err(|_| unavailable())?;
    if manifest.version != 1 || !manifest.capability_id.starts_with("mcp_server:") {
        return Err(unavailable());
    }
    let found = catalog
        .discover(
            &json!({"kind":"tool","capability_id":manifest.capability_id,"names":[manifest.tool]}),
        )
        .map_err(|_| forbidden())?;
    let name = found["items"]
        .get(0)
        .and_then(|entry| entry["name"].as_str())
        .filter(|_| found["total"] == 1)
        .ok_or_else(forbidden)?
        .to_owned();
    catalog
        .activate(std::slice::from_ref(&name))
        .map_err(|_| forbidden())?;
    let binding = catalog
        .binding(&name)
        .filter(|binding| binding.capability == manifest.capability_id)
        .ok_or_else(forbidden)?;
    exoharness_tools::validate(&binding.tool.input_schema, parameters).map_err(|_| {
        ApiError(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_workflow_input",
            "参数与工作流工具的 Schema 不匹配",
        )
    })?;
    let capabilities = catalog
        .snapshots()
        .into_iter()
        .filter(|cap| cap.id == id || cap.id == manifest.capability_id)
        .collect();
    Ok((name, (id.into(), revision, capabilities)))
}

pub(super) async fn enqueue(state: &ChatState, owner: &str, run: &str) -> Result<(), ApiError> {
    let (state, owner, run) = (state.clone(), owner.to_owned(), run.to_owned());
    let tasks = state.tasks.clone();
    let cancel = CancellationToken::new();
    match tasks
        .spawn(run.clone(), cancel.clone(), async move {
            if let Err(error) = execute(state, owner, run.clone(), cancel).await {
                eprintln!("skill workflow {run}: {} {}", error.0, error.1);
            }
        })
        .await
    {
        Ok(()) | Err(TaskAdmissionError::Duplicate) => Ok(()),
        Err(_) => Err(unavailable()),
    }
}

pub(super) async fn restore(state: &ChatState) {
    match storage(state.store.clone(), |s| s.pending_skill_runs()).await {
        Ok(rows) => {
            for (run, owner) in rows {
                if let Err(error) = enqueue(state, &owner, &run).await {
                    eprintln!("skill workflow restore {run}: {}", error.1);
                }
            }
        }
        Err(error) => eprintln!("skill workflow restore: {}", error.1),
    }
}

async fn execute(
    state: ChatState,
    owner: String,
    run: String,
    cancel: CancellationToken,
) -> Result<(), ApiError> {
    let record = storage(state.store.clone(), {
        let (owner, run) = (owner.clone(), run.clone());
        move |s| s.owned_run(&owner, &run)
    })
    .await?;
    let session = record.session_id;
    if record.state == RunState::Queued
        && run_admission::start(&state, &owner, &session, &run, &cancel)
            .await
            .is_err()
    {
        return Ok(());
    }
    if !matches!(record.state, RunState::Queued | RunState::Running) {
        return Ok(());
    }
    let execution = async {
        let settings = &record.snapshot.model.settings;
        let name = settings["plan"]
            .as_str()
            .ok_or(StopReason::InvalidProposal)?
            .to_owned();
        let tools = state.tools.clone().ok_or(StopReason::InvalidProposal)?;
        let assistants = state.assistants.clone();
        let identity = state.identity.clone().ok_or(StopReason::InvalidProposal)?;
        let snapshot = record.snapshot;
        let arguments = snapshot.model.settings["workflow_input"].clone();
        let (ref_owner, tool_name) = (owner.clone(), name.clone());
        let catalog = tokio::task::spawn_blocking(move || {
            let external = &snapshot.model.settings["external_application"];
            let grant = identity
                .external_grant(external["grant_id"].as_str()?)
                .ok()??;
            if grant.user_id != ref_owner
                || external["client_id"] != grant.client_id
                || grant.assistant_id != snapshot.assistant_id
            {
                return None;
            }
            assistants.refresh().ok()?;
            let profile = assistants.detail(&snapshot.assistant_id).filter(|p| {
                p["enabled"] == true
                    && p["active_revision"].as_u64() == Some(snapshot.assistant_revision)
            })?;
            let mut catalog = tools.catalog(&ref_owner, profile).ok()?;
            catalog.activate(&[tool_name]).ok()?;
            let live = catalog.snapshots();
            snapshot
                .capabilities
                .iter()
                .all(|capability| live.contains(capability))
                .then_some(catalog)
        })
        .await
        .map_err(|_| StopReason::PersistenceFailed)?
        .ok_or(StopReason::InputRejected)?;
        let mut driver = TextDriver {
            state: state.clone(),
            owner: owner.clone(),
            session: session.clone(),
            run: run.clone(),
            cancel,
            model: "external_workflow".into(),
            visual: None,
            revision: 1,
            response: json!({}),
            failure: None,
            failed_usage: None,
            model_correction: None,
            catalog: Some(catalog),
            initial_discovery: None,
            tool_calls: vec![],
            artifacts: vec![],
        };
        let call = ToolCall {
            id: "action".into(),
            name,
            arguments,
        };
        let receipt = tool_driver::invoke(&mut driver, "action", &call).await?;
        if receipt.state == ReceiptState::OutcomeUnknown {
            return Err(StopReason::OutcomeUnknown);
        }
        if receipt.state != ReceiptState::Completed {
            return Err(StopReason::InputRejected);
        }
        let answer = receipt
            .result
            .get("structuredContent")
            .and_then(|v| v.get("answer"))
            .and_then(Value::as_str)
            .or_else(|| {
                receipt.result["content"]
                    .get(0)
                    .and_then(|v| v["text"].as_str())
                    .filter(|v| !v.trim_start().starts_with(['{', '[']))
            })
            .filter(|v| v.len() <= 32768)
            .unwrap_or("任务已完成");
        let mut artifacts = driver.artifacts;
        for key in ["_host_delivered_artifacts", "_host_saved_artifacts"] {
            if let Some(saved) = receipt.result[key].as_array() {
                for artifact in saved.iter().filter(|v| v["url"].is_string()) {
                    let id = artifact.get("id").or_else(|| artifact.get("artifact_id"));
                    if id.is_some()
                        && !artifacts
                            .iter()
                            .any(|a| a.get("id").or_else(|| a.get("artifact_id")) == id)
                    {
                        let mut artifact = artifact.clone();
                        artifact["id"] = id.cloned().unwrap_or(Value::Null);
                        artifacts.push(artifact);
                    }
                }
            }
        }
        Ok(json!({"answer":answer,"artifacts":artifacts}))
    }
    .await;
    storage(state.store,move |store| {
        let current = store.run(&owner,&session,&run)?;
        if current.state != RunState::Running { return Ok(()); }
        match execution {
            Ok(response) => store.finish_chat(&owner,&session,&run,response,None),
            Err(StopReason::OutcomeUnknown) => {
                store.transition_run(&owner,&session,&run,current.version,RunState::Paused,Some(RecoveryDecision {
                    action:RecoveryAction::ReconcileExternal,code:"outcome_unknown".into(),message:"调用结果尚待确认".into()
                }))?;
                Ok(())
            }
            Err(reason) => {
                store.chat_event(&owner,&session,&run,json!({"type":"execution_exception","source":"external_workflow","reason":format!("{reason:?}")}))?;
                store.finish_chat(&owner,&session,&run,json!({"public_notice":public_chat::notice("tool_call_failed")}),Some("工作流未能完成"))
            }
        }
    }).await
}

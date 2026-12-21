// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Host adapter for a fixed workflow. Admission and tool receipts are shared
//! with chat, without building a model request or exposing a generic tool API.
use super::{ChatState, run_admission, text_driver::TextDriver, tool_driver};
use anyhow::{Context, Result, bail, ensure};

use exoharness_agent::{ReceiptState, StopReason};
use exoharness_configuration::{Assistants, Models};
use exoharness_contracts::{
    execution::{
        CapabilitySnapshot, ExecutionSnapshot, ModelSnapshot, RecoveryAction, RecoveryDecision,
        RunState,
    },
    invocation::InvocationState,
    model::ToolCall,
};
use exoharness_model_runtime::{CancellationToken, ModelRuntime};
use exoharness_storage_postgres::{RegistryAccess, StoreError};
use exoharness_tools::{Catalog, ToolRuntime};
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path, sync::Arc, time::Duration};
use tokio::sync::{Mutex, watch};

mod transport;
pub use transport::WorkflowApplication;
use transport::{PendingReceipt, Profile, Progress, ReceiptCheck};

pub struct WorkflowExecution {
    profile: Arc<Profile>,
    state: ChatState,
    runs: Mutex<HashMap<String, Active>>,
}
struct Active {
    driver: TextDriver,
    outputs: Vec<Value>,
    retried: bool,
    tools: HashMap<String, String>,
    terminal: bool,
}

impl WorkflowExecution {
    pub fn new(
        app: &WorkflowApplication,
        api: &crate::ApiState,
        assistants: Arc<Assistants>,
        models: Arc<Models>,
        runtime: Arc<ModelRuntime>,
        tasks: Arc<super::ChatTasks>,
        tools: Arc<ToolRuntime>,
    ) -> Self {
        Self {
            profile: app.profile.clone(),
            state: ChatState {
                store: api.execution.0.clone(),
                identity: api.credentials.identity.clone(),
                assistants,
                models,
                runtime,
                tasks,
                stop: api.stop.clone(),
                tools: Some(tools),
            },
            runs: Mutex::new(HashMap::new()),
        }
    }

    fn runtime_tools(&self) -> Arc<ToolRuntime> {
        self.state
            .tools
            .as_ref()
            .expect("workflow requires tools")
            .clone()
    }

    async fn run_ref(&self, id: &str) -> Result<(String, String, String)> {
        let profile = self.profile.clone();
        let identity = self.state.identity.clone();
        let (legacy_session, legacy_run) = ids(&profile.namespace, id)?;
        let store = self.state.store.clone();
        let run = format!("task-run-{id}");
        let session = format!("task-session-{id}");
        Ok(
            tokio::task::spawn_blocking(move || match store.external_run_owner(&run)? {
                Some(owner) => {
                    let subject = identity
                        .as_ref()
                        .context("缺少应用认证")?
                        .external_user_projection(&profile.client_id, &owner)?;
                    ensure!(
                        subject.is_some_and(|(user, _)| user == profile.user_id),
                        "应用用户不匹配"
                    );
                    let row = store.external_run(
                        &profile.client_id,
                        &owner,
                        &profile.assistant_id,
                        &run,
                    )?;
                    ensure!(
                        profile.workflows.contains_key(&row.workflow),
                        "未登记的工作流"
                    );
                    Ok::<_, anyhow::Error>((owner, session, run))
                }
                None => Ok((profile.client_id.clone(), legacy_session, legacy_run)),
            })
            .await??,
        )
    }
}

fn ids(namespace: &str, id: &str) -> Result<(String, String)> {
    ensure!(
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "任务编号无效"
    );
    Ok((
        format!("{namespace}-session-{id}"),
        format!("{namespace}-run-{id}"),
    ))
}

fn find_tools(catalog: &mut Catalog, names: &[String]) -> Result<HashMap<String, String>> {
    let mut result = HashMap::new();
    for name in names {
        let found = catalog.discover(&json!({"kind":"tool","names":[name]}))?;
        let items = found["items"].as_array().context("工具目录不可用")?;
        ensure!(
            items.len() == 1 && found["total"] == 1,
            "助理的工具未登记、未授权或名称有歧义：{name}"
        );
        result.insert(
            name.clone(),
            items[0]["name"].as_str().context("工具编号无效")?.into(),
        );
    }
    catalog.activate(&result.values().cloned().collect::<Vec<_>>())?;
    Ok(result)
}

// Persist only declarative inputs, never executable files or credentials.
pub(super) fn resources(
    profile: &Profile,
    tools: &ToolRuntime,
    owner: &str,
    id: &str,
    revision: i64,
) -> Result<Value> {
    let package =
        tools
            .skills
            .package_snapshot(&RegistryAccess::User(owner.into()), id, revision)?;
    let mut plan = json!({});
    for (key, path) in &profile.resources {
        let bytes = package.files.get(path).context("工作流资源不存在")?;
        plan[key] = serde_json::from_slice(bytes)?;
    }
    Ok(plan)
}

fn check_capabilities(
    frozen: &[CapabilitySnapshot],
    live: &[CapabilitySnapshot],
    skill: &str,
    pinned: Option<u64>,
) -> bool {
    frozen.len() == live.len()
        && frozen.iter().zip(live).all(|(saved, current)| {
            if saved.id == skill && pinned == Some(saved.revision) {
                // The saved text can outlive an update, but access cannot outlive its grant.
                current.id == skill
                    && current.allowed
                    && saved.allowed
                    && current.grant_revision == saved.grant_revision
                    && current.tool_schemas.is_empty()
                    && saved.tool_schemas.is_empty()
            } else {
                current == saved
            }
        })
}

impl WorkflowExecution {
    fn ready(&self) -> bool {
        self.state
            .assistants
            .list()
            .iter()
            .any(|p| p["id"] == self.profile.assistant_id && p["enabled"] == true)
    }

    fn stopped(&self) -> bool {
        *self.state.stop.borrow()
    }

    async fn start(&self, id: &str, task: String, input: Value) -> Result<Value> {
        let (owner, session, run) = self.run_ref(id).await?;
        let app = self.profile.clone();
        let kind = format!("{}_workflow", app.namespace);
        let tools = self.runtime_tools();
        let assistants = self.state.assistants.clone();
        let identity = self.state.identity.clone();
        let store = self.state.store.clone();
        let (catalog, bindings, record, templates) = tokio::task::spawn_blocking({
            let (owner, session, run, kind) = (owner.clone(), session.clone(), run.clone(),kind.clone());
            move || -> Result<_> {
                assistants.refresh()?;
                // Every new execution must have passed public admission. Historical
                // runs can resume only with their original identity and snapshot.
                let record = store.run(&owner, &session, &run)?;
                let assistant = &app.assistant_id;
                ensure!(record.snapshot.assistant_id == *assistant, "助理已变更");
                let saved = &record.snapshot.model.settings;
                let entry = app.task(&task)?;
                if run.starts_with("task-run-") {
                    ensure!(saved["workflow"] == entry.0.as_str(), "任务与工作流不匹配");
                    let external = &saved["external_application"];
                    let grant = identity.as_ref().context("缺少应用认证")?
                        .external_grant(external["grant_id"].as_str().context("缺少应用授权")?)?
                        .context("应用授权已过期或撤销")?;
                    ensure!(grant.user_id == owner && grant.assistant_id == *assistant
                        && external["client_id"] == grant.client_id && grant.client_id == app.client_id,
                        "应用授权与任务不匹配");
                }
                let profiles = assistants.list();
                let profile = profiles.iter().find(|p| p["id"] == *assistant && p["enabled"] == true)
                    .context("请在 Harness 启用已分配的助理")?;
                let mut catalog = tools.catalog(&owner, profile.clone())?;
                let (skill_id,revision,bindings,capabilities) = prepare(&app,&mut catalog,entry.0)?;
                let pinned = saved["plan"].is_object().then_some(saved);
                let pinned_revision = pinned.and_then(|settings| settings["skill_revision"].as_u64());
                let templates = match pinned {
                    Some(settings) => {
                        ensure!(settings["skill_id"] == skill_id, "Skill 授权已变化");
                        settings["plan"].clone()
                    }
                    None => resources(&app,&tools, &owner, &skill_id, revision)?,
                };
                let assistant_id = profile["id"].as_str().context("助理编号无效")?.to_owned();
                let active_revision = profile["active_revision"].as_u64().context("助理版本无效")?;
                let snapshot = ExecutionSnapshot {
                    version: 1, assistant_id, assistant_revision: active_revision,
                    model: ModelSnapshot { config_id: kind.clone(), revision: 1, adapter: "fixed_workflow".into(),
                        settings: json!({"execution_kind":kind,"skill_id":skill_id,"skill_revision":revision,"workflow_input":input}) },
                    capabilities, max_consecutive_identical_calls: 3, requires_execution: false,
                };
                ensure!(record.snapshot.assistant_revision == snapshot.assistant_revision
                    && check_capabilities(&record.snapshot.capabilities, &snapshot.capabilities,
                        &skill_id, pinned_revision)
                    && (run.starts_with("task-run-") || record.snapshot == snapshot),
                    "工作流的助理、能力或输入已变化");
                Ok((catalog, bindings, record, templates))
            }
        }).await??;
        let cancel = CancellationToken::new();
        let retried = record.state == RunState::Paused;
        match record.state {
            RunState::Queued => run_admission::start(&self.state, &owner, &session, &run, &cancel)
                .await
                .map_err(|_| anyhow::anyhow!("助理运行未能开始"))?,
            RunState::Paused
                if record
                    .recovery
                    .as_ref()
                    .is_some_and(|v| v.action == RecoveryAction::Resume) =>
            {
                loop {
                    let (store, sid, rid, owner) = (
                        self.state.store.clone(),
                        session.clone(),
                        run.clone(),
                        owner.clone(),
                    );
                    let result = tokio::task::spawn_blocking(move || {
                        let current = store.run(&owner, &sid, &rid)?;
                        store.transition_run(
                            &owner,
                            &sid,
                            &rid,
                            current.version,
                            RunState::Running,
                            None,
                        )
                    })
                    .await?;
                    match result {
                        Ok(_) => break,
                        Err(StoreError::CapacityWaiting) if !self.stopped() => {
                            tokio::time::sleep(Duration::from_millis(500)).await
                        }
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            RunState::Running | RunState::Succeeded => {}
            RunState::Paused
                if record
                    .recovery
                    .as_ref()
                    .is_some_and(|d| d.action == RecoveryAction::ReconcileExternal) =>
            {
                let store = self.state.store.clone();
                let step = tokio::task::spawn_blocking(move || -> Result<_> {
                    let id = store.pending_mcp_invocation(&owner, &session, &run)?;
                    Ok(id.and_then(|v| v.strip_prefix(&format!("{run}:")).map(str::to_owned)))
                })
                .await??;
                return Err(PendingReceipt(
                    step.context("未找到可核对的任务编号，请联系管理员确认原任务")?,
                )
                .into());
            }
            _ => bail!("此运行已结束，请检查生成记录"),
        }
        self.runs.lock().await.insert(
            id.into(),
            Active {
                tools: bindings,
                outputs: vec![],
                retried,
                terminal: record.state == RunState::Succeeded,
                driver: TextDriver {
                    state: self.state.clone(),
                    owner,
                    session,
                    run,
                    cancel,
                    model: kind,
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
                },
            },
        );
        Ok(templates)
    }

    async fn progress(&self, id: &str, update: Value) -> Result<()> {
        let (owner, session, run) = self.run_ref(id).await?;
        let store = self.state.store.clone();
        tokio::task::spawn_blocking(move || store.chat_event(&owner, &session, &run, update))
            .await??;
        Ok(())
    }

    async fn cancelled(&self, id: &str) -> Result<bool> {
        let (owner, session, run) = self.run_ref(id).await?;
        let store = self.state.store.clone();
        Ok(
            tokio::task::spawn_blocking(move || match store.run(&owner, &session, &run) {
                Ok(record) => Ok(record.state == RunState::Cancelled),
                Err(StoreError::NotFound) => Ok(false),
                Err(error) => Err(error),
            })
            .await??,
        )
    }

    async fn check_receipt(&self, id: &str, step: &str) -> Result<ReceiptCheck> {
        let (owner, session, run) = self.run_ref(id).await?;
        let store = self.state.store.clone();
        let invocation = format!("{run}:{step}");
        tokio::task::spawn_blocking(move || -> Result<_> {
            let pending = store.pending_mcp_invocation(&owner, &session, &run)?;
            let receipt = store.invocation(&owner, &session, &run, &invocation)?;
            let current = store.run(&owner, &session, &run)?;
            if current.state == RunState::Cancelled {
                return Ok(ReceiptCheck::Cancelled);
            }
            Ok(match receipt.state {
                InvocationState::Succeeded
                    if current.state == RunState::Running
                        || current
                            .recovery
                            .as_ref()
                            .is_some_and(|d| d.action == RecoveryAction::Resume) =>
                {
                    ReceiptCheck::Completed
                }
                InvocationState::Submitted | InvocationState::OutcomeUnknown
                    if pending.as_ref() == Some(&invocation) =>
                {
                    ReceiptCheck::Waiting
                }
                InvocationState::Submitted | InvocationState::OutcomeUnknown => {
                    ReceiptCheck::Unconfirmed
                }
                _ => ReceiptCheck::Failed,
            })
        })
        .await?
    }

    async fn call(
        &self,
        id: &str,
        step: &str,
        tool: &str,
        args: Value,
        progress: watch::Sender<Option<Progress>>,
    ) -> Result<Value> {
        let mut runs = self.runs.lock().await;
        let active = runs.get_mut(id).context("运行未启动")?;
        ensure!(!active.terminal, "已完成的运行无需重新生成");
        let name = active
            .tools
            .get(tool)
            .context("该步骤未获助理授权")?
            .clone();
        // A completed receipt wins over regenerated arguments. This also
        // keeps signed reference URLs or retained upstream asset IDs stable.
        let mut key = step.to_owned();
        for n in 0..=3 {
            if n != 0 {
                key = format!("{step}-retry-{n}");
            }
            let (store, session, run, owner) = (
                self.state.store.clone(),
                active.driver.session.clone(),
                active.driver.run.clone(),
                active.driver.owner.clone(),
            );
            let identity = self.state.identity.clone();
            let invocation = format!("{run}:{key}");
            let existing = tokio::task::spawn_blocking(move || {
                let current = store.run(&owner, &session, &run)?;
                if current.state != RunState::Running {
                    return Err(StoreError::Conflict);
                }
                if let Some(external) = current.snapshot.model.settings.get("external_application")
                {
                    let grant = identity
                        .as_ref()
                        .ok_or(StoreError::NotAuthorized)?
                        .external_grant(
                            external["grant_id"]
                                .as_str()
                                .ok_or(StoreError::NotAuthorized)?,
                        )
                        .map_err(|_| StoreError::NotAuthorized)?
                        .ok_or(StoreError::NotAuthorized)?;
                    if grant.user_id != owner
                        || grant.assistant_id != current.snapshot.assistant_id
                        || external["client_id"] != grant.client_id
                    {
                        return Err(StoreError::NotAuthorized);
                    }
                }
                store.invocation(&owner, &session, &run, &invocation)
            })
            .await?;
            match existing {
                Ok(record) if record.state == InvocationState::Succeeded => {
                    return call_payload(&record.result.context("工具回执缺少结果")?);
                }
                Ok(record)
                    if matches!(
                        record.state,
                        InvocationState::RejectedBeforeExecution
                            | InvocationState::FailedAfterExecution
                    ) && active.retried
                        && n < 3 =>
                {
                    continue;
                }
                Ok(record) if record.state == InvocationState::Prepared => {
                    let call = ToolCall {
                        id: key.clone(),
                        name,
                        arguments: record.intent.arguments,
                    };
                    return invoke(&mut active.driver, &key, &call, progress).await;
                }
                Ok(record)
                    if matches!(
                        record.state,
                        InvocationState::Submitted | InvocationState::OutcomeUnknown
                    ) =>
                {
                    return Err(PendingReceipt(key).into());
                }
                Ok(_) => bail!("该步骤未完成，可以继续已保存的运行"),
                Err(StoreError::NotFound) => break,
                Err(error) => return Err(error.into()),
            }
        }
        let call = ToolCall {
            id: key.clone(),
            name,
            arguments: args,
        };
        invoke(&mut active.driver, &key, &call, progress).await
    }

    async fn publish(&self, id: &str, name: &str, path: &Path) -> Result<String> {
        let (owner, session, run) = self.run_ref(id).await?;
        let file = std::fs::File::open(path)?;
        let name = name.to_owned();
        let artifacts = self.runtime_tools().artifacts.clone();
        let output = tokio::task::spawn_blocking(move || {
            artifacts.publish_file(&owner, &session, &run, &name, file)
        })
        .await??;
        let value = json!({"id":output.artifact.id,"filename":output.artifact.filename,"content_type":output.artifact.content_type,
            "url":output.url,"download_url":output.download_url,"size_bytes":output.artifact.size_bytes,"sha256":output.artifact.sha256});
        if let Some(active) = self.runs.lock().await.get_mut(id) {
            super::artifact_collection::append(&mut active.outputs, vec![value]);
        }
        Ok(output.url)
    }

    async fn copy_artifact(&self, id: &str, artifact: &str, target: &Path, max: u64) -> Result<()> {
        let (owner, _, run) = self.run_ref(id).await?;
        let artifact = artifact.to_owned();
        let artifacts = self.runtime_tools().artifacts.clone();
        let (record, source) =
            tokio::task::spawn_blocking(move || artifacts.open_owned(&owner, &artifact)).await??;
        ensure!(
            record.run_id == run && record.size_bytes > 0 && record.size_bytes as u64 <= max,
            "生成文件与此运行不匹配"
        );
        let pending = target.with_extension("download");
        let bytes = tokio::io::copy(
            &mut tokio::fs::File::from_std(source),
            &mut tokio::fs::File::create(&pending).await?,
        )
        .await?;
        ensure!(bytes == record.size_bytes as u64, "生成文件不完整");
        tokio::fs::rename(pending, target).await?;
        Ok(())
    }

    async fn finish(&self, id: &str, error: Option<&str>) -> Result<()> {
        let active = self.runs.lock().await.remove(id);
        if active.as_ref().is_some_and(|active| active.terminal) {
            return Ok(());
        }
        let (owner, session, run) = self.run_ref(id).await?;
        let error = error.map(str::to_owned);
        tokio::task::spawn_blocking({
            let store = self.state.store.clone();
            move || -> Result<()> {
                if let Some(message) = error {
                    let current = match store.run(&owner, &session, &run) {
                        Err(StoreError::NotFound) => return Ok(()),
                        other => other?,
                    };
                    if current.state == RunState::Running {
                        store.transition_run(&owner, &session, &run, current.version, RunState::Paused, Some(RecoveryDecision {
                            action: RecoveryAction::Resume, code: "external_workflow_incomplete".into(), message,
                        }))?;
                    } else if current.state == RunState::Queued {
                        store.finish_chat(&owner, &session, &run, json!({"public_notice":crate::public_chat::notice("capability_permission_required")}), Some(&message))?;
                    }
                } else if let Some(active) = active {
                    store.finish_chat(&owner, &session, &run, json!({
                        "answer":"任务已完成", "artifacts":active.outputs, "tool_calls":active.driver.tool_calls
                    }), None)?;
                }
                Ok(())
            }
        }).await??;
        Ok(())
    }
}

pub(super) fn prepare(
    profile: &Profile,
    catalog: &mut Catalog,
    workflow: &str,
) -> Result<(
    String,
    i64,
    HashMap<String, String>,
    Vec<CapabilitySnapshot>,
)> {
    let names = &profile
        .workflows
        .get(workflow)
        .context("未登记的工作流")?
        .tools;
    let bindings = find_tools(catalog, names)?;
    let skills = catalog.discover(&json!({"kind":"skill","query":profile.skill}))?;
    let mut exact = skills["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["name"] == profile.skill);
    let skill = exact.next().context("缺少 Skill 授权")?;
    ensure!(exact.next().is_none(), "Skill 有歧义");
    let id = skill["id"].as_str().context("Skill 无编号")?;
    let revision = skill["revision"].as_i64().context("Skill 无版本")?;
    let snapshots = catalog
        .snapshots()
        .into_iter()
        .filter(|cap| {
            cap.id == id
                || cap
                    .tool_schemas
                    .keys()
                    .any(|name| bindings.values().any(|value| value == name))
        })
        .collect();
    Ok((id.into(), revision, bindings, snapshots))
}

async fn invoke(
    driver: &mut TextDriver,
    key: &str,
    call: &ToolCall,
    target: watch::Sender<Option<Progress>>,
) -> Result<Value> {
    let (store, owner, session, run, cancel) = (
        driver.state.store.clone(),
        driver.owner.clone(),
        driver.session.clone(),
        driver.run.clone(),
        driver.cancel.clone(),
    );
    let (tx, mut rx) = watch::channel(None);
    let call = tool_driver::invoke_with_progress(driver, key, call, Some(tx));
    tokio::pin!(call);
    let mut status_check = tokio::time::interval(Duration::from_secs(1));
    let receipt = loop {
        tokio::select! {biased;
            result = &mut call => break result,
            _ = status_check.tick() => {
                let (store, owner, session, run) = (store.clone(), owner.clone(), session.clone(), run.clone());
                if tokio::task::spawn_blocking(move || store.run(&owner, &session, &run)
                    .is_ok_and(|record| record.state == RunState::Cancelled)).await.unwrap_or(false) {
                    cancel.cancel();
                }
            }
            changed = rx.changed() => {
                if changed.is_err() { break call.await; }
                let update = rx.borrow_and_update().clone();
                if let Some(update) = update {
                    let message = update.message.as_deref().unwrap_or_default();
                    let stage = if let Some(bracketed) = message.strip_prefix('[') {
                        bracketed.split_once(']').map(|(stage, _)| stage)
                    } else {
                        message.split_once(':').map(|(stage, _)| stage)
                    }.unwrap_or_default();
                    target.send_replace(Some(Progress {
                        percent: (update.progress / update.total.unwrap_or(100.0).max(1.0) * 100.0).clamp(0.0, 100.0),
                        stage: stage.to_owned(),
                    }));
                }
            }
        }
    }.map_err(|reason| match reason {
        StopReason::OutcomeUnknown => PendingReceipt(key.to_owned()).into(),
        StopReason::Cancelled => anyhow::anyhow!("任务已停止"),
        _ => anyhow::anyhow!("工具暂时不可用"),
    })?;
    match receipt.state {
        ReceiptState::Completed => {}
        ReceiptState::OutcomeUnknown => return Err(PendingReceipt(key.to_owned()).into()),
        ReceiptState::RejectedBeforeExecution if receipt.result["_host_input_rejection"] == 1 => {
            bail!("生成参数与服务要求不匹配，请联系管理员检查工具配置")
        }
        ReceiptState::RejectedBeforeExecution => bail!("生成服务暂时不可用，恢复后可继续"),
        ReceiptState::FailedAfterExecution => bail!("当前片段未完成，已保存的素材可以继续使用"),
    }
    call_payload(&receipt.result)
}

fn call_payload(result: &Value) -> Result<Value> {
    let mut data = result
        .get("structuredContent")
        .cloned()
        .or_else(|| {
            result["content"]
                .as_array()?
                .iter()
                .filter_map(|v| v["text"].as_str())
                .find_map(|s| serde_json::from_str::<Value>(s).ok())
                .filter(Value::is_object)
        })
        .unwrap_or_else(|| result.clone());
    ensure!(data.is_object(), "工具返回格式无效");
    for key in ["_host_saved_artifacts", "_host_delivered_artifacts"] {
        if let Some(value) = result.get(key) {
            data[key] = value.clone();
        }
    }
    Ok(data)
}

#[cfg(test)]
#[path = "../../tests/unit/workflow_execution.rs"]
mod tests;

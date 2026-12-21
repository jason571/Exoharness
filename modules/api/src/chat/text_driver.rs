// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Streaming model adapter; capability dispatch is a separate provider module.
use super::ChatState;
use crate::errors::storage;
use async_trait::async_trait;
use exoharness_agent::{Driver, EngineState, Receipt, StopReason};
use exoharness_contracts::model::{ChatRequest, Completion, ToolCall};
use exoharness_model_runtime::{CancellationToken, ErrorKind, TextSink};
use serde_json::{Value, json};
use std::{future::Future, pin::Pin};

/// Incremental text is persisted before it becomes visible over SSE. Awaiting
/// the write bounds memory and propagates disconnect/cancel/DB failure upstream.
struct JournalSink {
    state: ChatState,
    owner: String,
    session: String,
    run: String,
    failed: bool,
}
impl TextSink for JournalSink {
    fn push<'a>(
        &'a mut self,
        text: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), ()>> + Send + 'a>> {
        Box::pin(async move {
            let owner = self.owner.clone();
            let session = self.session.clone();
            let run = self.run.clone();
            let payload = json!({"type":"text_delta","delta":text});
            let result = storage(self.state.store.clone(), move |s| {
                s.chat_event(&owner, &session, &run, payload)
            })
            .await;
            self.failed |= result.is_err();
            result.map(|_| ()).map_err(|_| ())
        })
    }
}

pub(super) struct TextDriver {
    pub state: ChatState,
    pub owner: String,
    pub session: String,
    pub run: String,
    pub model: String,
    pub visual: Option<super::attachments::VisualTurn>,
    pub revision: u64,
    pub cancel: CancellationToken,
    pub response: Value,
    pub failure: Option<&'static str>,
    pub failed_usage: Option<exoharness_contracts::model::Usage>,
    pub model_correction: Option<exoharness_agent::ModelCorrection>,
    pub catalog: Option<exoharness_tools::Catalog>,
    pub initial_discovery: Option<exoharness_agent::InitialDiscovery>,
    pub tool_calls: Vec<String>,
    pub artifacts: Vec<Value>,
}
#[async_trait]
impl Driver for TextDriver {
    fn take_model_failure(&mut self) -> Option<exoharness_agent::FailedModel> {
        self.failed_usage
            .take()
            .map(|usage| exoharness_agent::FailedModel {
                usage,
                correction: self.model_correction.take(),
            })
    }
    fn initial_discovery(&self) -> Option<&exoharness_agent::InitialDiscovery> {
        self.initial_discovery.as_ref()
    }
    fn cancelled(&self) -> bool {
        self.cancel.is_cancelled() || *self.state.stop.borrow()
    }
    fn tools(
        &self,
        fallback: &[exoharness_contracts::model::Tool],
    ) -> Vec<exoharness_contracts::model::Tool> {
        self.catalog
            .as_ref()
            .map_or_else(|| fallback.to_vec(), |c| c.schemas())
    }
    fn requires_execution(&self, requested: bool) -> bool {
        requested
            || self
                .catalog
                .as_ref()
                .is_some_and(|c| c.requires_execution())
    }
    fn request_tools(
        &mut self,
        entries: &[exoharness_core::context::JournalEntry],
        fallback: &[exoharness_contracts::model::Tool],
    ) -> Vec<exoharness_contracts::model::Tool> {
        if let Some(catalog) = self.catalog.as_mut() {
            catalog.set_result_reader_context(exoharness_agent::requires_result_reader(entries));
        }
        if let Some(view) = exoharness_agent::workflow_view(entries)
            && let Some(catalog) = self.catalog.as_mut()
            && let Some(mut tools) = catalog.workflow_schemas(&view.tools)
        {
            if super::publication_checkpoint::restrict(entries, &view.invocation, view.required) {
                // Only the saved-file delivery step may run here. Discovery
                // cannot reload a renderer and accidentally execute it twice.
                tools.retain(|tool| view.tools.contains(&tool.name));
                return tools;
            }
            return catalog.contextual_schemas(tools);
        }
        if let Some((names, workflow)) = exoharness_agent::evidence_stage(entries)
            && let Some(tools) = self
                .catalog
                .as_ref()
                .and_then(|catalog| catalog.entry_schemas(&names, &workflow))
        {
            return tools;
        }
        if let Some((names, workflow)) = exoharness_agent::initial_skill_tools(entries)
            && let Some(tools) = self
                .catalog
                .as_ref()
                .and_then(|catalog| catalog.entry_schemas(&names, &workflow))
        {
            return self.catalog.as_ref().unwrap().contextual_schemas(tools);
        }
        if let Some(catalog) = self.catalog.as_mut()
            && entries.iter().rev().find_map(|entry| match entry {
                exoharness_core::context::JournalEntry::ToolExchange { tool, result, .. } => Some(
                    tool == "sandbox_run"
                        && result["_host_sandbox_failure"] == 1
                        && result["execution"]["cleanup_confirmed"] == true
                        && result["workspace_id"].is_string(),
                ),
                exoharness_core::context::JournalEntry::User(_) => Some(false),
                _ => None,
            }) == Some(true)
        {
            // Only the frozen catalog can expose these schemas. Execution
            // still checks current grants and the workspace revision.
            let _ = catalog.workflow_schemas(&["workspace_edit".into(), "workspace_read".into()]);
        }
        self.tools(fallback)
    }
    fn independent_pending(
        &self,
        entries: &[exoharness_core::context::JournalEntry],
        call: &exoharness_contracts::model::ToolCall,
    ) -> bool {
        self.catalog
            .as_ref()
            .and_then(|c| c.binding(&call.name))
            .is_some_and(|binding| binding.capability == exoharness_tools::SANDBOX_ID)
            && super::publication_checkpoint::independent_pending(entries, call)
    }
    async fn model(&mut self, key: &str, request: ChatRequest) -> Result<Completion, StopReason> {
        // A queued Run can outlive its original grants. Never send a stale
        // authorized index, tool schema or Skill text to the model.
        if let (Some(tools), Some(catalog)) = (&self.state.tools, &self.catalog) {
            tools
                .recheck_policy(catalog, &self.owner)
                .await
                .map_err(|error| match error {
                    exoharness_tools::ToolError::Authorization => {
                        self.failure = Some(super::USER_POLICY_CHANGED);
                        StopReason::InputRejected
                    }
                    _ => StopReason::PersistenceFailed,
                })?;
        }
        let sequence: u32 = key
            .strip_prefix("model-")
            .and_then(|s| s.parse().ok())
            .filter(|n| *n > 0 && *n <= 128)
            .ok_or(StopReason::InvalidProposal)?;
        let own = self.owner.clone();
        let sid = self.session.clone();
        let rid = self.run.clone();
        let mut input = json!(&request);
        let visual = if let Some(turn) = &self.visual {
            let tools = self.state.tools.as_ref().ok_or(StopReason::InputRejected)?;
            let (media, references) = turn.bind(&request, &tools.artifacts, &self.owner, &self.run).await
                .ok_or_else(|| {
                    self.failure = Some("图片或视频不可用，未发送模型请求");
                    StopReason::InputRejected
                })?;
            input["visual_inputs"] = references;
            Some(media)
        } else {
            None
        };
        storage(self.state.store.clone(), move |s| {
            s.chat_model_start_sequence(&own, &sid, &rid, sequence, &input)
        })
        .await
        .map_err(|_| StopReason::PersistenceFailed)?;
        let mut stop = self.state.stop.clone();
        let mut sink = JournalSink {
            state: self.state.clone(),
            owner: self.owner.clone(),
            session: self.session.clone(),
            run: self.run.clone(),
            failed: false,
        };
        let answer = if self.cancelled() {
            None
        } else {
            tokio::select! {biased;
                _=stop.changed()=>{self.cancel.cancel();None},
                _=self.cancel.cancelled()=>None,
                result=self.state.runtime.stream_with_visuals(&self.model,self.revision,request,self.cancel.clone(),&mut sink,visual)=>Some(result)
            }
        };
        let result = match answer {
            Some(Ok(completion)) => {
                self.failure = None;
                if completion.configuration_revision != self.revision {
                    return Err(StopReason::ModelIncomplete);
                }
                let usage = &completion.usage;
                self.response = json!({"answer":completion.text,"model":{"name":completion.model_name,"provider":completion.provider_name,"model_id":completion.model_id,"api":"chat"},
                    "usage":{"input_tokens":usage.input_tokens,"output_tokens":usage.output_tokens,"total_tokens":usage.input_tokens.zip(usage.output_tokens).map(|(a,b)|a.saturating_add(b)),"cache_read_tokens":usage.cache_read_tokens,"cache_write_tokens":usage.cache_write_tokens},"proposed_calls":completion.calls,"tool_calls":[],"warnings":[],"artifacts":[]});
                Ok(completion)
            }
            Some(Err(error)) => {
                self.model_correction = match error.response_diagnostic {
                    Some("tool_arguments_invalid_json") => {
                        Some(exoharness_agent::ModelCorrection::ToolArgumentsJson)
                    }
                    Some("tool_name_not_loaded") => {
                        Some(exoharness_agent::ModelCorrection::ToolNotLoaded)
                    }
                    Some("tool_call_id_reused") => {
                        Some(exoharness_agent::ModelCorrection::CallIdReused)
                    }
                    Some("tool_arguments_not_object") => {
                        Some(exoharness_agent::ModelCorrection::ArgumentsNotObject)
                    }
                    _ => None,
                };
                // A failed provider request without a usage receipt cannot be
                // charged as zero or as the preceding successful call.
                self.failed_usage = Some(error.usage.clone().unwrap_or_default());
                self.response = json!({"model_error":{"kind":format!("{:?}",error.kind),"http_status":error.status,"retry_after_seconds":error.retry_after_seconds},"usage":error.usage.as_ref().map(|u|json!({"input_tokens":u.input_tokens,"output_tokens":u.output_tokens,"total_tokens":u.input_tokens.zip(u.output_tokens).map(|(a,b)|a.saturating_add(b))}))});
                self.response["model_error"]["diagnostic"] = json!(error.response_diagnostic);
                if let Some(binding) = error.binding {
                    self.response["model"] = *binding;
                }
                self.failure = Some(match error.kind {
                    ErrorKind::InvalidRequest if error.response_diagnostic == Some("visual_input_unavailable") =>
                        "图片或视频读取校验失败，本次未向模型发送请求",
                    ErrorKind::Timeout => "模型请求超时，本次已停止；不会自动重复请求",
                    ErrorKind::Http | ErrorKind::ProviderRejected => match error.status {
                        Some(522) => "模型网关连接上游超时，未收到模型结果，未自动重发",
                        Some(504 | 524) => "模型网关等待上游响应超时，未自动重发",
                        Some(429) => "模型服务限制了请求频率，请检查服务配额和并发限制",
                        Some(401 | 403) => "模型服务拒绝访问，请检查模型凭据和访问权限",
                        Some(500..=599) => "模型上游服务暂时不可用，未自动重发",
                        _ => "模型服务拒绝请求，请核对追踪中的状态码和模型请求配置",
                    },
                    ErrorKind::OutputLimit => "模型输出超过上限，本次已停止，没有提交工具执行",
                    ErrorKind::Busy => "模型并发队列已满，请稍后重试",
                    ErrorKind::InvalidResponse => {
                        "模型返回的响应或工具调用无效，本次已停止；该步骤未执行，已有结果已保留"
                    }
                    _ => "模型响应未完成，本次已停止，没有自动重试",
                });
                Err(StopReason::ModelIncomplete)
            }
            None => {
                // No receipt for this request: never persist the preceding
                // completion's usage or proposed calls as a cancelled reply.
                let binding = self.response.get("model").cloned();
                self.failed_usage = None;
                self.model_correction = None;
                self.response = json!({"answer":"","model":binding,"usage":null,"proposed_calls":[],"model_error":{"kind":"Cancelled","usage_reported":false}});
                self.failure = Some("服务停止或运行取消，模型请求已终止");
                Err(StopReason::Cancelled)
            }
        };
        let own = self.owner.clone();
        let sid = self.session.clone();
        let rid = self.run.clone();
        let response = self.response.clone();
        let error = self.failure;
        storage(self.state.store.clone(), move |s| {
            s.chat_model_finish_sequence(&own, &sid, &rid, sequence, &response, error)
        })
        .await
        .map_err(|_| StopReason::PersistenceFailed)?;
        if sink.failed {
            Err(StopReason::PersistenceFailed)
        } else {
            result
        }
    }
    fn batch_selection(&mut self, remaining: &[exoharness_agent::PendingCall]) {
        if let Some(catalog) = self.catalog.as_mut() {
            catalog.retain_batch_tools(remaining.iter().map(|p| p.call.name.as_str()));
        }
    }
    async fn invoke(&mut self, key: &str, call: &ToolCall) -> Result<Receipt, StopReason> {
        super::tool_driver::invoke(self, key, call).await
    }
    async fn record_notice(&mut self, notice: Value) -> Result<(), StopReason> {
        let (owner, session, run) = (self.owner.clone(), self.session.clone(), self.run.clone());
        storage(self.state.store.clone(), move |s| {
            s.chat_event(&owner, &session, &run, notice)
        })
        .await
        .map_err(|_| StopReason::PersistenceFailed)
    }
    async fn save(&mut self, state: &EngineState) -> Result<(), StopReason> {
        let mut metadata =
            serde_json::to_value(state).map_err(|_| StopReason::PersistenceFailed)?;
        // Exact histories live in the request journal, not control metadata.
        metadata
            .as_object_mut()
            .ok_or(StopReason::PersistenceFailed)?
            .remove("entries");
        // Exact proposed arguments are already in execution_model_calls.
        // Cursor metadata must not duplicate potentially large authored files.
        if let Some(pending) = metadata["pending"].as_array_mut() {
            for value in pending {
                value["call"]
                    .as_object_mut()
                    .ok_or(StopReason::PersistenceFailed)?
                    .remove("arguments");
            }
        }
        metadata["journal_reference"] =
            json!({"model_requests":state.model_calls,"session":self.session,"run":self.run});
        let own = self.owner.clone();
        let sid = self.session.clone();
        let rid = self.run.clone();
        storage(self.state.store.clone(), move |s| {
            s.chat_agent_cursor(&own, &sid, &rid, &metadata)
        })
        .await
        .map_err(|_| StopReason::PersistenceFailed)
    }
}

// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Original chat API compatibility; execution, persistence and stream are split.
mod artifact_collection;
mod attachments;
mod control;
mod external;
pub(crate) mod external_runs;
mod publication_checkpoint;
mod run_admission;
mod skill_workflow;
pub(crate) mod workflow_execution;
mod isolation;
mod start;
mod stream;
mod tasks;
mod text_driver;
mod tool_driver;
mod worker;
mod history;
use crate::{ApiState, auth};
use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware,
    routing::{get, post},
};
use exoharness_configuration::{Assistants, Models};
use exoharness_model_runtime::ModelRuntime;
use exoharness_storage_postgres::PostgresStore;
pub use external_runs::restore_external_workflows;
use std::sync::Arc;
pub use tasks::{ChatTasks, TaskAdmissionError};

const MCP_ACCESS_CHANGED: &str = "工具配置或权限已变更，本次未提交工具调用";
const USER_POLICY_CHANGED: &str = "用户的能力权限已变更，本次未发送模型请求";

#[derive(Clone)]
struct ChatState {
    store: PostgresStore,
    models: Arc<Models>,
    assistants: Arc<Assistants>,
    runtime: Arc<ModelRuntime>,
    stop: tokio::sync::watch::Receiver<bool>,
    tasks: Arc<ChatTasks>,
    tools: Option<Arc<exoharness_tools::ToolRuntime>>,
    identity: Option<Arc<exoharness_identity::AuthStore>>,
}
pub fn chat_router(
    api: ApiState,
    models: Arc<Models>,
    assistants: Arc<Assistants>,
    runtime: Arc<ModelRuntime>,
) -> Router {
    chat_router_with_tasks(
        api,
        models,
        assistants,
        runtime,
        Arc::new(ChatTasks::default()),
    )
}
pub fn chat_router_with_tasks(
    api: ApiState,
    models: Arc<Models>,
    assistants: Arc<Assistants>,
    runtime: Arc<ModelRuntime>,
    tasks: Arc<ChatTasks>,
) -> Router {
    chat_router_with_tools(api, models, assistants, runtime, tasks, None)
}
pub fn chat_router_with_tools(
    api: ApiState,
    models: Arc<Models>,
    assistants: Arc<Assistants>,
    runtime: Arc<ModelRuntime>,
    tasks: Arc<ChatTasks>,
    tools: Option<Arc<exoharness_tools::ToolRuntime>>,
) -> Router {
    let state = ChatState {
        identity: api.credentials.identity.clone(),
        store: api.execution.0.clone(),
        models,
        assistants,
        runtime,
        stop: api.stop.clone(),
        tasks,
        tools,
    };
    Router::new()
        .route("/v1/evaluation/identity", get(isolation::identity))
        .route(
            "/v1/sessions/{session}/turns",
            post(start::turn).layer(DefaultBodyLimit::max(attachments::MAX_REQUEST_BYTES)),
        )
        .route("/v1/runs/{run}/events", get(stream::events))
        .route("/v1/runs/{run}/cancel", post(control::cancel))
        .route("/v1/runs/{run}/resume", post(control::resume))
        .layer(middleware::from_fn_with_state(api, auth::gate))
        .with_state(state)
}

/// The external router supplies its own application and user authorization.
pub(crate) fn external_chat_router(
    api: ApiState,
    models: Arc<Models>,
    assistants: Arc<Assistants>,
    runtime: Arc<ModelRuntime>,
    tasks: Arc<ChatTasks>,
    tools: Option<Arc<exoharness_tools::ToolRuntime>>,
    workflows: Option<crate::WorkflowApplication>,
) -> Router {
    let state = ChatState {
        store: api.execution.0.clone(),
        models,
        assistants,
        runtime,
        stop: api.stop.clone(),
        tasks,
        tools,
        identity: api.credentials.identity.clone(),
    };
    external_runs::router(state.clone(), workflows).merge(
        Router::new()
            .route(
                "/v1/external/chat",
                post(external::send).layer(DefaultBodyLimit::max(attachments::MAX_REQUEST_BYTES)),
            )
            .route(
                "/v1/external/sessions/{session}/turns",
                post(start::turn).layer(DefaultBodyLimit::max(attachments::MAX_REQUEST_BYTES)),
            )
            .with_state(state),
    )
}

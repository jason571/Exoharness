// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use super::{
    ChatState, skill_workflow, stream,
    workflow_execution::{self, WorkflowApplication},
};
use crate::{
    auth::Principal,
    errors::{ApiError, storage},
    public_chat,
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    routing::get,
};
use exoharness_contracts::execution::{ExecutionSnapshot, ModelSnapshot};
use exoharness_identity::external::Grant;
use exoharness_storage_postgres::{ExternalRun, ExternalRunRequest};
use serde::Deserialize;
use serde_json::{Value, json};

impl WorkflowApplication {
    pub async fn restore(&self, api: &crate::ApiState) -> anyhow::Result<()> {
        let store = api.execution.0.clone();
        let profile = self.profile.clone();
        let identity = api
            .credentials
            .identity
            .clone()
            .ok_or_else(|| anyhow::anyhow!("missing application identity"))?;
        let rows = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
            let prefix = format!("{}.", profile.namespace);
            let mut pending = Vec::new();
            for row in store.pending_external_runs(&profile.client_id, &prefix)? {
                if profile.workflows.contains_key(&row.workflow)
                    && identity
                        .external_user_projection(&profile.client_id, &row.owner)?
                        .is_some_and(|(subject, _)| subject == profile.user_id)
                {
                    match store.external_run(
                        &profile.client_id,
                        &row.owner,
                        &profile.assistant_id,
                        &row.run_id,
                    ) {
                        Ok(_) => pending.push(row),
                        Err(exoharness_storage_postgres::StoreError::NotFound) => continue,
                        Err(error) => return Err(error.into()),
                    }
                }
            }
            Ok(pending)
        })
        .await??;
        for row in rows {
            if let Err(error) = self
                .workflows
                .enqueue(&row.run_id, &row.workflow, row.input)
                .await
            {
                eprintln!("workflow recovery {}: {}", row.run_id, error);
            }
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Runs {
    chat: ChatState,
    worker: Option<WorkflowApplication>,
}

pub async fn restore_external_workflows(
    api: &crate::ApiState,
    models: std::sync::Arc<exoharness_configuration::Models>,
    assistants: std::sync::Arc<exoharness_configuration::Assistants>,
    runtime: std::sync::Arc<exoharness_model_runtime::ModelRuntime>,
    tasks: std::sync::Arc<super::ChatTasks>,
    tools: std::sync::Arc<exoharness_tools::ToolRuntime>,
) {
    skill_workflow::restore(&ChatState {
        identity: api.credentials.identity.clone(),
        store: api.execution.0.clone(),
        models,
        assistants,
        runtime,
        tasks,
        tools: Some(tools),
        stop: api.stop.clone(),
    })
    .await;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunInput {
    workflow: String,
    input: Value,
}

pub(super) fn router(chat: ChatState, worker: Option<WorkflowApplication>) -> Router {
    Router::new()
        .route("/v1/external/runs", get(list).post(submit))
        .route("/v1/external/runs/{run}", get(detail))
        .route("/v1/external/runs/{run}/events", get(events))
        .route(
            "/v1/external/runs/{run}/cancel",
            axum::routing::post(cancel),
        )
        .with_state(Runs { chat, worker })
}

fn request_key(headers: &HeaderMap) -> Result<String, ApiError> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty() && v.len() <= 128 && v.bytes().all(|b| b.is_ascii_graphic()))
        .map(str::to_owned)
        .ok_or(ApiError(
            StatusCode::BAD_REQUEST,
            "idempotency_key_required",
            "请提供有效的 Idempotency-Key",
        ))
}

fn record<'a>(grant: &'a Grant, input: &'a RunInput, key: &'a str) -> ExternalRunRequest<'a> {
    ExternalRunRequest {
        client: &grant.client_id,
        owner: &grant.user_id,
        assistant: &grant.assistant_id,
        key,
        workflow: &input.workflow,
        input: &input.input,
    }
}

async fn submit(
    State(state): State<Runs>,
    Extension(grant): Extension<Grant>,
    headers: HeaderMap,
    Json(input): Json<RunInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    accept(state, grant, request_key(&headers)?, input).await
}

fn workflow_unavailable() -> ApiError {
    ApiError(
        StatusCode::NOT_FOUND,
        "workflow_unavailable",
        "此应用没有可用的同名工作流",
    )
}
fn unavailable() -> ApiError {
    ApiError(
        StatusCode::SERVICE_UNAVAILABLE,
        "workflow_unavailable",
        "任务服务暂不可用，请沿用原幂等键查询",
    )
}

async fn accept(
    state: Runs,
    grant: Grant,
    key: String,
    input: RunInput,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    if !input.input.is_object() || input.workflow.is_empty() || input.workflow.len() > 96 {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "invalid_workflow_input",
            "请提供工作流编号及 JSON 对象参数",
        ));
    }
    if *state.chat.stop.borrow() {
        return Err(unavailable());
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| unavailable())?;
    let id = format!(
        "external-run-admission-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    let (sender, receiver) = tokio::sync::oneshot::channel();
    state
        .chat
        .tasks
        .clone()
        .submit(id, async move {
            let _ = sender.send(admit(state, grant, key, input).await);
        })
        .await
        .map_err(|_| unavailable())?;
    receiver.await.map_err(|_| unavailable())?
}

async fn admit(
    state: Runs,
    grant: Grant,
    key: String,
    input: RunInput,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (old, body, key) = storage(state.chat.store.clone(), {
        let grant = grant.clone();
        move |store| {
            Ok((
                store.external_run_receipt(&record(&grant, &input, &key))?,
                input,
                key,
            ))
        }
    })
    .await?;
    if let Some(row) = old {
        enqueue(&state, &grant, &row).await?;
        return Ok((StatusCode::OK, Json(reply(row, true))));
    }
    let mut worker_profile = None;
    let mut title = body.workflow.clone();
    if !body.workflow.starts_with("skill:") {
        let host = state
            .worker
            .as_ref()
            .filter(|host| host.profile.accepts(&grant, &body.workflow))
            .ok_or_else(workflow_unavailable)?;
        title = host.profile.workflows[&body.workflow].title.clone();
        worker_profile = Some(host.profile.clone());
        restrict_worker_user(&state, host, &grant).await?;
        host.workflows
            .validate(&body.workflow, &body.input)
            .await
            .map_err(|error| {
                ApiError(
                    error,
                    "invalid_workflow_input",
                    "请检查工作流参数和引用的素材",
                )
            })?;
    }
    let tools = state.chat.tools.clone().ok_or_else(unavailable)?;
    let assistants = state.chat.assistants.clone();
    let owner = grant.user_id.clone();
    let assistant = grant.assistant_id.clone();
    let workflow = body.workflow.clone();
    let parameters = body.input.clone();
    let (revision, capability_data, plan) = tokio::task::spawn_blocking(move || {
        let unauthorized = || {
            ApiError(
                StatusCode::FORBIDDEN,
                "workflow_not_authorized",
                "助理未获此工作流所需的 Skill 或能力授权",
            )
        };
        assistants.refresh().map_err(|_| unavailable())?;
        let profile = assistants
            .detail(&assistant)
            .filter(|v| v["enabled"] == true)
            .ok_or_else(unauthorized)?;
        let revision = profile["active_revision"]
            .as_u64()
            .ok_or_else(unavailable)?;
        let mut catalog = tools.catalog(&owner, profile).map_err(|_| unavailable())?;
        if let Some(skill) = workflow.strip_prefix("skill:") {
            let (plan, capabilities) =
                skill_workflow::prepare(&tools, &mut catalog, &owner, skill, &parameters)?;
            Ok::<_, ApiError>((revision, capabilities, json!(plan)))
        } else {
            let profile = worker_profile.ok_or_else(workflow_unavailable)?;
            let (id, revision_id, _, caps) =
                workflow_execution::prepare(&profile, &mut catalog, &workflow)
                    .map_err(|_| unauthorized())?;
            let plan = workflow_execution::resources(&profile, &tools, &owner, &id, revision_id)
                .map_err(|_| unavailable())?;
            Ok((revision, (id, revision_id, caps), plan))
        }
    })
    .await
    .map_err(|_| unavailable())??;
    if !body.workflow.starts_with("skill:") {
        state
            .worker
            .as_ref()
            .ok_or_else(workflow_unavailable)?
            .workflows
            .validate_plan(&plan)
            .await
            .map_err(|_| unavailable())?;
    }
    let (skill, skill_revision, capabilities) = capability_data;
    let snapshot = ExecutionSnapshot {
        version: 1,
        assistant_id: grant.assistant_id.clone(),
        assistant_revision: revision,
        model: ModelSnapshot {
            config_id: "external_workflow".into(),
            revision: 1,
            adapter: "fixed_workflow".into(),
            settings: json!({
                "execution_kind":"external_workflow", "workflow":body.workflow,"skill_id":skill,"skill_revision":skill_revision,
                "plan":plan, "workflow_input":body.input,
                "external_application":{"client_id":grant.client_id,"grant_id":grant.id}
            }),
        },
        capabilities,
        max_consecutive_identical_calls: 3,
        requires_execution: false,
    };
    let (row, created) = storage(state.chat.store.clone(), {
        let grant = grant.clone();
        move |store| store.create_external_run(&record(&grant, &body, &key), &snapshot, &title)
    })
    .await?;
    enqueue(&state, &grant, &row).await?;
    Ok((
        if created {
            StatusCode::ACCEPTED
        } else {
            StatusCode::OK
        },
        Json(reply(row, !created)),
    ))
}

async fn enqueue(state: &Runs, grant: &Grant, row: &ExternalRun) -> Result<(), ApiError> {
    if matches!(row.status.as_str(), "queued" | "pending" | "running") {
        if row.workflow.starts_with("skill:") {
            return skill_workflow::enqueue(&state.chat, &row.owner, &row.run_id).await;
        }
        let app = state
            .worker
            .as_ref()
            .filter(|app| app.profile.accepts(grant, &row.workflow))
            .ok_or_else(workflow_unavailable)?;
        restrict_worker_user(state, app, grant).await?;
        app.workflows
            .enqueue(&row.run_id, &row.workflow, row.input.clone())
            .await
            .map_err(|_| unavailable())?;
    }
    Ok(())
}

async fn restrict_worker_user(
    state: &Runs,
    app: &WorkflowApplication,
    grant: &Grant,
) -> Result<(), ApiError> {
    let identity = state.chat.identity.clone().ok_or_else(unavailable)?;
    let (client, owner) = (grant.client_id.clone(), grant.user_id.clone());
    let linked =
        tokio::task::spawn_blocking(move || identity.external_user_projection(&client, &owner))
            .await
            .map_err(|_| unavailable())?
            .map_err(|_| unavailable())?;
    if linked.is_some_and(|(subject, _)| subject == app.profile.user_id) {
        return Ok(());
    }
    Err(workflow_unavailable())
}

fn reply(row: ExternalRun, replayed: bool) -> Value {
    let mut value = serde_json::to_value(row).expect("external run serializes");
    value["replayed"] = json!(replayed);
    value["events_url"] = json!(format!(
        "/v1/external/runs/{}/events",
        value["run_id"].as_str().unwrap_or_default()
    ));
    value["result"] = public_chat::task_result(value["result"].take());
    value["progress"] = public_chat::event(value["progress"].take()).unwrap_or(Value::Null);
    if value["status"] == "succeeded" {
        if value["progress"].is_null() {
            value["progress"] = json!({"type":"task_progress"});
        }
        value["progress"]["percent"] = json!(100);
    }
    value
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListQuery {
    #[serde(default)]
    active: bool,
    limit: Option<i64>,
    offset: Option<i64>,
}
async fn list(
    State(state): State<Runs>,
    Extension(grant): Extension<Grant>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let limit = query.limit.unwrap_or(20);
    let offset = query.offset.unwrap_or_default();
    if !(1..=100).contains(&limit) || !(0..=1_000_000).contains(&offset) {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "invalid_page",
            "任务分页参数无效",
        ));
    }
    let mut rows = storage(state.chat.store, move |store| {
        store.external_runs(
            &grant.client_id,
            &grant.user_id,
            &grant.assistant_id,
            query.active,
            limit + 1,
            offset,
        )
    })
    .await?;
    let has_more = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Ok(Json(
        json!({"runs":rows.into_iter().map(|row| reply(row,false)).collect::<Vec<_>>(),"has_more":has_more}),
    ))
}
async fn detail(
    State(state): State<Runs>,
    Extension(grant): Extension<Grant>,
    Path(run): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let row = storage(state.chat.store, move |store| {
        store.external_run(&grant.client_id, &grant.user_id, &grant.assistant_id, &run)
    })
    .await?;
    Ok(Json(reply(row, false)))
}

async fn events(
    State(state): State<Runs>,
    Extension(principal): Extension<Principal>,
    Path(run): Path<String>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    let mut response = stream::with_metadata(state.chat, principal, run, headers, None).await?;
    response.headers_mut().insert(
        "x-accel-buffering",
        axum::http::HeaderValue::from_static("no"),
    );
    Ok(response)
}

async fn cancel(
    State(state): State<Runs>,
    Extension(principal): Extension<Principal>,
    Extension(grant): Extension<Grant>,
    Path(run): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let result =
        super::control::cancel(State(state.chat), Extension(principal), Path(run.clone())).await?;
    if let Some(worker) = state.worker.filter(|app| {
        grant.client_id == app.profile.client_id && grant.assistant_id == app.profile.assistant_id
    }) {
        worker.workflows.cancel(&run).await;
    }
    Ok(result)
}

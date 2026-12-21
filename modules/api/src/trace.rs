// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Management trace adapters. No mutation, provider calls or execution retries.
use crate::{
    ApiState, Surface,
    auth::{self, Principal, Role},
    errors::{ApiError, storage},
};
use axum::{
    Extension, Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    middleware,
    routing::get,
};
use exoharness_configuration::Assistants;
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;
pub(crate) fn router(state: ApiState, assistants: Arc<Assistants>) -> Router {
    if state.surface != Surface::Management {
        return Router::new();
    }
    Router::new()
        .route("/v1/trace/observations", axum::routing::post(observations))
        .route("/v1/trace/sessions", get(sessions))
        .route("/v1/trace/runs", get(runs))
        .route("/v1/trace/runs/{run}", get(detail))
        .route("/v1/trace/runs/{run}/invocation", get(invocation))
        .route(
            "/v1/trace/runs/{run}/requests/{logical}/{attempt}",
            get(request),
        )
        .layer(Extension(assistants))
        .layer(middleware::from_fn_with_state(state.clone(), auth::gate))
        .with_state(state)
}
fn authorize(p: &Principal) -> Result<(), ApiError> {
    if p.role == Role::Admin {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::FORBIDDEN,
            "management_required",
            "此页面仅供管理端查看",
        ))
    }
}
#[derive(Deserialize, Default)]
struct Page {
    session_id: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
    event_after: Option<u64>,
    event_limit: Option<usize>,
    compact: Option<bool>,
    part: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservationQuery {owners:Vec<String>,after:i64,id:String,limit:i64}
async fn observations(State(s):State<ApiState>,Extension(p):Extension<Principal>,Json(q):Json<ObservationQuery>)->Result<Json<Vec<Value>>,ApiError>{
    authorize(&p)?;
    storage(s.execution.0.clone(),move|db|db.observations(&q.owners,q.after,&q.id,q.limit)).await.map(Json)
}
async fn sessions(
    State(s): State<ApiState>,
    Extension(p): Extension<Principal>,
    Query(q): Query<Page>,
) -> Result<Json<Vec<Value>>, ApiError> {
    authorize(&p)?;
    let mut rows = storage(s.execution.0.clone(), move |store| {
        store.trace_sessions(
            q.session_id.as_deref(),
            q.limit.unwrap_or(100),
            q.offset.unwrap_or(0),
        )
    })
    .await?;
    if let Some(identity) = s.credentials.identity.clone() {
        let ids = rows
            .iter()
            .filter_map(|row| row["owner_user_id"].as_str())
            .map(str::to_owned)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        // An optional display label must never prevent administrators opening a trace.
        if !ids.is_empty()
            && let Ok(labels) =
                crate::identity::work(identity, move |store| store.user_labels(&ids)).await
        {
            for row in &mut rows {
                if let Some(name) = row["owner_user_id"].as_str().and_then(|id| labels.get(id)) {
                    row["owner_label"] = Value::String(name.clone());
                }
            }
        }
    }
    Ok(Json(rows))
}
async fn runs(
    State(s): State<ApiState>,
    Extension(p): Extension<Principal>,
    Query(q): Query<Page>,
) -> Result<Json<Vec<Value>>, ApiError> {
    authorize(&p)?;
    let id = q.session_id.ok_or(ApiError(
        StatusCode::BAD_REQUEST,
        "session_required",
        "请选择一个会话",
    ))?;
    storage(s.execution.0.clone(), move |store| {
        store.trace_runs(&id, q.limit.unwrap_or(100), q.offset.unwrap_or(0))
    })
    .await
    .map(Json)
}
async fn detail(
    State(s): State<ApiState>,
    Extension(p): Extension<Principal>,
    Extension(assistants): Extension<Arc<Assistants>>,
    Path(run): Path<String>,
    Query(q): Query<Page>,
) -> Result<Json<Value>, ApiError> {
    authorize(&p)?;
    let mut page = storage(s.execution.0.clone(), move |store| {
        store.trace_run_page(
            &run,
            q.event_after.unwrap_or(0),
            q.event_limit.unwrap_or(256),
            q.compact.unwrap_or(false),
        )
    })
    .await?;
    if let Some(facts) = page.pointer_mut("/run/execution_evidence")
        && let (Some(id), Some(rev)) = (facts["assistant_id"].as_str(), facts["revision"].as_u64())
        && let Some(label) = assistants.revision_label(id, rev)
    {
        facts["assistant_name"] = Value::String(label);
    }
    Ok(Json(page))
}
async fn request(
    State(s): State<ApiState>,
    Extension(p): Extension<Principal>,
    Path((run, logical, attempt)): Path<(String, String, i64)>,
    Query(q): Query<Page>,
) -> Result<Json<Value>, ApiError> {
    authorize(&p)?;
    storage(s.execution.0.clone(), move |store| {
        store.trace_request(&run, &logical, attempt, q.part.as_deref())
    })
    .await
    .map(Json)
}

#[derive(Deserialize)]
struct InvocationPart {
    invocation_id: String,
    part: String,
}

async fn invocation(
    State(s): State<ApiState>,
    Extension(p): Extension<Principal>,
    Path(run): Path<String>,
    Query(q): Query<InvocationPart>,
) -> Result<Json<Value>, ApiError> {
    authorize(&p)?;
    storage(s.execution.0.clone(), move |store| {
        store.trace_invocation_part(&run, &q.invocation_id, &q.part)
    })
    .await
    .map(Json)
}

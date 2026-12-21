// SPDX-License-Identifier: AGPL-3.0-only
//! Opaque installation identifiers, accessible to management and owned evaluators.
use super::ChatState;
use crate::{
    auth::{Principal, Role},
    errors::ApiError,
};
use axum::{Extension, Json, extract::State, http::StatusCode};
use serde_json::{Value, json};
use std::sync::OnceLock;

pub(super) async fn identity(
    State(state): State<ChatState>,
    Extension(p): Extension<Principal>,
) -> Result<Json<Value>, ApiError> {
    if p.role != Role::Admin && !(p.role == Role::User && p.id.starts_with("exo_eval_")) {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "evaluation_only",
            "仅供隔离评估使用",
        ));
    }
    let unavailable = || {
        ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "evaluation_unavailable",
            "无法核对评估环境",
        )
    };
    let tools = state.tools.ok_or_else(unavailable)?;
    static INSTANCE: OnceLock<String> = OnceLock::new();
    let mut seed = [0u8; 16];
    getrandom::fill(&mut seed).map_err(|_| unavailable())?;
    let instance = INSTANCE.get_or_init(|| u128::from_le_bytes(seed).to_string());
    let embedding = state
        .runtime
        .history_provider()
        .await
        .map(|e| e.revision().to_owned());
    tokio::task::spawn_blocking(move || -> Result<_,ApiError> {
        Ok(Json(json!({"instance":instance,"execution":state.store.evaluation_namespace()?,
        "registry":tools.registry.0.evaluation_namespace()?,"packages":tools.skills.package_namespace()?,
        "embedding":embedding,"protocol":1})))
    }).await.map_err(|_|unavailable())?
}

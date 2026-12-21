// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use super::ConfigurationState;
use crate::{auth, errors::ApiError};
use axum::{
    Extension, Json,
    extract::{Path, State},
};
use serde_json::Value;

pub(super) async fn assistant_list(
    State(state): State<ConfigurationState>,
) -> Result<Json<Vec<Value>>, ApiError> {
    super::assistant_writes::work(state, |s| {
        s.assistants.refresh()?;
        Ok(s.assistants.list())
    })
    .await
    .map(Json)
}
pub(super) async fn assistant_detail(
    State(state): State<ConfigurationState>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    super::assistant_writes::work(state, move |s| {
        s.assistants.refresh()?;
        super::assistant_authorization::current(&s.assistants, &id)
    })
    .await
    .map(Json)
}
pub(super) async fn user_profiles(
    state: &ConfigurationState,
    principal: &auth::Principal,
) -> Result<crate::identity::choices::PortalAssistants, ApiError> {
    super::assistant_writes::work(state.clone(), |s| s.assistants.refresh()).await?;
    if !state.management
        && let Some(identity) = state.identity.clone()
    {
        let id = principal.id.clone();
        let assistants = state.assistants.clone();
        return Ok(crate::identity::work(identity, move |store| {
            crate::identity::choices::for_user(store, &assistants, &id)
        })
        .await?);
    }
    Ok(crate::identity::choices::fallback(&state.assistants))
}
pub(super) async fn default_assistant(
    State(state): State<ConfigurationState>,
    Extension(principal): Extension<auth::Principal>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(user_profiles(&state, &principal).await?.current))
}

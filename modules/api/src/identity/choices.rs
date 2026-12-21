// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use super::{IdentityError, IdentityState, work};
use crate::auth::Principal;
use axum::{Extension, Json, extract::State, http::StatusCode};
use exoharness_configuration::Assistants;
use exoharness_identity::{AssistantChoices, AuthError, AuthStore};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) struct PortalAssistants {
    pub current: Value,
    pub(crate) options: Vec<Value>,
}

impl PortalAssistants {
    pub fn allows(&self, id: &str) -> bool {
        self.options.iter().any(|entry| entry["id"] == id)
    }
}

// Resolve the same authorized set for settings, new conversations and execution.
// The existing global fallback is used only when the assigned default is unavailable.
pub(crate) fn resolve(assistants: &Assistants, choices: AssistantChoices) -> PortalAssistants {
    let mut current = assistants.public_profile(&choices.default_id);
    if current.is_null() {
        current = assistants.default_public();
    }
    let mut options = Vec::new();
    if !current.is_null() {
        options.push(current.clone());
    }
    for id in choices.additional {
        if options.first().is_some_and(|p| p["id"] == id) {
            continue;
        }
        let profile = assistants.public_profile(&id);
        if profile.is_null() {
            continue;
        }
        if choices.selected.as_ref() == Some(&id) {
            current = profile.clone();
        }
        options.push(profile);
    }
    PortalAssistants { current, options }
}

pub(crate) fn fallback(assistants: &Assistants) -> PortalAssistants {
    let current = assistants.default_public();
    PortalAssistants {
        options: vec![current.clone()],
        current,
    }
}

pub(crate) fn for_user(
    store: &AuthStore,
    assistants: &Assistants,
    user: &str,
) -> Result<PortalAssistants, AuthError> {
    Ok(match store.assistant_choices(user)? {
        Some(choices) => resolve(assistants, choices),
        None => fallback(assistants),
    })
}

pub(crate) fn permits(store: &AuthStore, assistants: &Assistants, user: &str, id: &str) -> bool {
    store
        .assistant_choices(user)
        .ok()
        .flatten()
        .is_some_and(|choices| resolve(assistants, choices).allows(id))
}

pub(super) async fn available(
    State(state): State<IdentityState>,
    Extension(principal): Extension<Principal>,
) -> Result<Json<Value>, IdentityError> {
    let profiles = work(state.store, move |store| {
        state
            .assistants
            .refresh()
            .map_err(|_| AuthError::Conflict("助理配置正在更新，请刷新重试".into()))?;
        Ok(store
            .assistant_choices(&principal.id)?
            .map(|choices| resolve(&state.assistants, choices)))
    })
    .await?
    .ok_or_else(IdentityError::not_found)?;
    let choices: Vec<_> = profiles
        .options
        .iter()
        .map(|p| json!({"id":p["id"],"display_name":p["display_name"]}))
        .collect();
    Ok(Json(
        json!({"current_id":profiles.current["id"],"assistants":choices}),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    agent_profile_id: String,
}

pub(super) async fn select(
    State(state): State<IdentityState>,
    Extension(principal): Extension<Principal>,
    Json(input): Json<Selection>,
) -> Result<Json<Value>, IdentityError> {
    let id = input.agent_profile_id;
    let changed = work(state.store, move |store| {
        let Ok(_lease) = state.assistants.assignment(&id) else {
            return Ok(false);
        };
        store.choose_assistant(&principal.id, &id)
    })
    .await?;
    if !changed {
        return Err(IdentityError::new(
            StatusCode::FORBIDDEN,
            "assistant_not_allowed",
            "该助理已不可选，请重新选择",
        ));
    }
    Ok(Json(json!({"updated":true})))
}

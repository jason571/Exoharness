// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Direct application chat composes existing admission, persistence and SSE.
use super::{ChatState, attachments, start, stream};
use crate::{
    auth::Principal,
    errors::{ApiError, storage},
};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    response::Response,
};
use exoharness_identity::external::Grant;
use exoharness_storage_postgres::ExternalChatMessage;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    prompt: String,
    #[serde(default)]
    attachments: Vec<Value>,
    stream: Option<bool>,
}

pub(super) async fn send(
    State(state): State<ChatState>,
    Extension(principal): Extension<Principal>,
    Extension(grant): Extension<Grant>,
    headers: HeaderMap,
    attachments::TurnBody(body, uploads): attachments::TurnBody<Request>,
) -> Result<Response, ApiError> {

    if body.stream == Some(false) || body.prompt.trim().is_empty() || body.prompt.len() > 32 * 1024
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "invalid_chat_input",
            "请提供有效消息，stream 使用 true 或省略",
        ));
    }
    // Historical device-bound grants cannot bypass their narrower scope.
    if grant.device_id.is_some() || grant.require_device_id {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "not_authorized",
            "此凭证不能使用直接对话接口",
        ));
    }
    let after = stream::cursor(&headers)?;
    let key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .filter(|key| {
            !key.is_empty() && key.len() <= 128 && key.bytes().all(|b| b.is_ascii_graphic())
        })
        .ok_or(ApiError(
            StatusCode::BAD_REQUEST,
            "idempotency_key_required",
            "每条新消息需要唯一的 Idempotency-Key；重连沿用原值",
        ))?
        .to_owned();
    let mut fingerprint = json!({"prompt":body.prompt,"attachments":body.attachments});
    if !uploads.is_empty() {
        fingerprint["files"] = json!(uploads.iter().map(|(i,file)|(i,&file.digest)).collect::<Vec<_>>());
    }
    let digest = format!("{:x}",Sha256::digest(fingerprint.to_string().as_bytes()));
    let message = ExternalChatMessage {
        client_id: grant.client_id.clone(),
        key,
        digest,
    };
    let (owner, assistant, lookup) = (
        principal.id.clone(),
        grant.assistant_id.clone(),
        message.clone(),
    );
    let existing = storage(state.store.clone(), move |s| {
        s.external_chat_receipt(&owner, &assistant, &lookup)
    })
    .await?;
    let receipt = if let Some(run) = existing {
        json!({"session_id":run.session_id,"turn_id":run.turn_id,"run_id":run.id,"status":run.state,"replayed":true})
    } else {
        if after > 0 {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "request_not_found",
                "未找到该消息的执行记录，不能使用此游标创建新任务",
            ));
        }
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|_| {
            ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "admission_unavailable",
                "本次未提交请求",
            )
        })?;
        let id = format!(
            "external-admission-{}",
            nonce.iter().map(|b| format!("{b:02x}")).collect::<String>()
        );
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let owned_state = state.clone();
        let owned_principal = principal.clone();
        state
            .tasks
            .submit(id, async move {
                let result = admit(owned_state, owned_principal, grant, message, body, uploads).await;
                let _ = sender.send(result);
            })
            .await
            .map_err(|_| {
                ApiError(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "admission_unavailable",
                    "服务暂时无法接收新消息；本次未提交请求",
                )
            })?;
        receiver.await.map_err(|_| {
            ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "admission_interrupted",
                "提交回执暂不可用，请沿用原消息和幂等键核对状态",
            )
        })??
    };
    let run = receipt["run_id"]
        .as_str()
        .ok_or(ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "invalid_receipt",
            "执行回执暂不可用",
        ))?
        .to_owned();
    let mut metadata = receipt.clone();
    metadata["type"] = json!("accepted");
    let mut response =
        stream::with_metadata(state, principal, run, headers, Some(metadata)).await?;
    for (header, field) in [
        ("x-exoharness-session-id", "session_id"),
        ("x-exoharness-turn-id", "turn_id"),
        ("x-exoharness-run-id", "run_id"),
    ] {
        if let Some(value) = receipt[field]
            .as_str()
            .and_then(|value| HeaderValue::from_str(value).ok())
        {
            response.headers_mut().insert(header, value);
        }
    }
    response.headers_mut().insert(
        "idempotency-replayed",
        HeaderValue::from_static(if receipt["replayed"] == true {
            "true"
        } else {
            "false"
        }),
    );
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    Ok(response)
}

async fn admit(
    state: ChatState,
    principal: Principal,
    grant: Grant,
    message: ExternalChatMessage,
    body: Request,
    uploads: attachments::Uploads,
) -> Result<Value, ApiError> {
    let (assistants, id) = (state.assistants.clone(), grant.assistant_id.clone());
    let profile = tokio::task::spawn_blocking(move || {
        assistants.refresh().map_err(|_| {
            ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "assistant_unavailable",
                "助理暂不可用",
            )
        })?;
        let profile = assistants.delegated_profile(&id);
        if profile.is_null() {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "assistant_unavailable",
                "助理暂不可用",
            ));
        }
        Ok(profile)
    })
    .await
    .map_err(|_| {
        ApiError(
            StatusCode::SERVICE_UNAVAILABLE,
            "assistant_unavailable",
            "助理暂不可用",
        )
    })??;
    let (owner, client) = (principal.id.clone(), grant.client_id.clone());
    let session = storage(state.store.clone(), move |s| {
        s.external_chat_session(&owner, &client, &profile)
    })
    .await?;
    let (_, Json(receipt)) = start::turn(
        State(state.clone()),
        Extension(principal),
        Path(session),
        Some(Extension(grant)),
        Some(Extension(message)),
        attachments::TurnBody(start::external_request(body.prompt, body.attachments), uploads),
    )
    .await?;
    Ok(receipt)
}

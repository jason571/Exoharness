// SPDX-License-Identifier: AGPL-3.0-only
use super::{ConfigurationState, model_requests};
use crate::errors::ApiError;
use axum::{Json, body::Bytes, extract::State, http::StatusCode};
use exoharness_configuration::embedding::Provider;
use exoharness_model_runtime::{ModelRuntime, history_provider::HistoryError as E};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    expected_revision: u64,
    provider: Provider,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    clear_key: bool,
}
fn error(e: E) -> ApiError {
    let (code, msg) = match e {
        E::Config => (
            "embedding_config",
            "无法读取或保存向量模型配置，请检查配置目录权限",
        ),
        E::Busy => ("embedding_busy", "向量模型正在加载或测试，请稍后再试"),
        E::Conflict => ("embedding_conflict", "配置已更新，请重新加载后再保存"),
        E::InvalidLocal => (
            "embedding_local",
            "请检查服务端模型目录中的 bge.onnx、vocab.txt 和 ONNX 运行库",
        ),
        E::Gpu => (
            "embedding_gpu",
            "GPU 推理未通过，请检查显卡编号、可用显存和 CUDA 运行库",
        ),
        E::InvalidApi => (
            "embedding_api",
            "请填写模型名及以 /embeddings 结尾的 HTTPS 地址。本机回环地址允许 HTTP。",
        ),
        E::Endpoint => (
            "embedding_endpoint",
            "向量接口未响应或拒绝请求，请检查地址、模型和批量输入支持",
        ),
        E::Auth => ("embedding_auth", "向量接口认证失败，请检查 API Key"),
        E::Dimensions => (
            "embedding_dimensions",
            "向量模型必须输出 1024 维，请检查模型配置",
        ),
        E::Response => (
            "embedding_response",
            "返回的向量无效，请检查批量响应格式、索引和数值",
        ),
    };
    ApiError(
        if matches!(e, E::Conflict | E::Busy) {
            StatusCode::CONFLICT
        } else {
            StatusCode::UNPROCESSABLE_ENTITY
        },
        code,
        msg,
    )
}
fn runtime(state: ConfigurationState) -> Result<Arc<ModelRuntime>, ApiError> {
    state.runtime.ok_or_else(|| error(E::Config))
}
pub(super) async fn read(State(state): State<ConfigurationState>) -> Result<Json<Value>, ApiError> {
    runtime(state)?
        .history_configuration()
        .await
        .map(Json)
        .map_err(error)
}
async fn apply(
    state: ConfigurationState,
    body: Bytes,
    save: bool,
) -> Result<Json<Value>, ApiError> {
    if body.len() > 16384 {
        return Err(error(E::InvalidApi));
    }
    let request: Request = model_requests::parse(body)?;
    runtime(state)?
        .configure_history(
            request.provider,
            request.api_key,
            request.clear_key,
            request.expected_revision,
            save,
        )
        .await
        .map(Json)
        .map_err(error)
}
pub(super) async fn test(
    State(state): State<ConfigurationState>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    apply(state, body, false).await
}
pub(super) async fn save(
    State(state): State<ConfigurationState>,
    body: Bytes,
) -> Result<Json<Value>, ApiError> {
    apply(state, body, true).await
}

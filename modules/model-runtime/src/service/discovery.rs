// SPDX-License-Identifier: AGPL-3.0-only
//! Administrator-initiated local catalog discovery. No inference or persistence.
use super::ModelRuntime;
use crate::{
    ErrorKind,
    errors::{ModelError, Result},
    transport,
};
use serde_json::{Value, json};
use std::time::Duration;

fn label(v: &Value) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 256 && !s.chars().any(char::is_control))
}
impl ModelRuntime {
    pub async fn discover_local(
        &self,
        base: &str,
        key: Option<&str>,
        voices: bool,
    ) -> Result<Value> {
        if !exoharness_configuration::local_endpoint(base)
            || key.is_some_and(|s| s.len() > 65536 || s.chars().any(char::is_control))
        {
            return Err(ModelError::new(ErrorKind::InvalidRequest));
        }
        let _admission = self
            .admission
            .clone()
            .try_acquire_owned()
            .map_err(|_| ModelError::new(ErrorKind::Busy))?;
        let request = async {
            let _permit = self
                .active
                .acquire()
                .await
                .map_err(|_| ModelError::new(ErrorKind::Busy))?;
            let fetch = |path: &str| {
                let request = self
                    .client
                    .get(format!("{}/{}", base.trim_end_matches('/'), path));
                let request = if let Some(k) = key {
                    request.bearer_auth(k)
                } else {
                    request
                };
                async move {
                    transport::json_response(
                        transport::checked(request).await?,
                        self.policy.response_bytes.min(256 * 1024),
                    )
                    .await
                }
            };
            let source = fetch("models").await?;
            let items = source["data"]
                .as_array()
                .ok_or_else(|| ModelError::new(ErrorKind::InvalidResponse))?;
            let models = items
                .iter()
                .filter_map(|m| {
                    let id = label(&m["id"])?;
                    let kind = match m["type"].as_str() {
                        Some(k @ ("llm" | "asr" | "tts")) => Some(k),
                        _ => None,
                    };
                    Some(json!({"id":id,"model_type":kind}))
                })
                .take(256)
                .collect::<Vec<_>>();
            let mut result = json!({"models":models,"voices":[]});
            // Voices are an optional extension. A missing endpoint must allow manual entry.
            if voices
                && let Ok(v) = fetch("audio/voices").await
                && let Some(items) = v["data"].as_array()
            {
                result["voice_model"] = json!(label(&v["model"]));
                result["voices"] = json!(
                    items
                        .iter()
                        .filter_map(|voice| {
                            let id = label(&voice["id"])?;
                            Some(json!({"id":id,"name":label(&voice["name"])}))
                        })
                        .take(128)
                        .collect::<Vec<_>>()
                );
            }
            Ok(result)
        };
        tokio::select! {
            biased;
            _=self.shutdown.cancelled()=>Err(ModelError::new(ErrorKind::Cancelled)),
            r=tokio::time::timeout(self.policy.timeout.min(Duration::from_secs(12)),request)=>r.unwrap_or_else(|_|Err(ModelError::new(ErrorKind::Timeout))),
        }
    }
}

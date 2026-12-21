// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! A credential-bearing invocation snapshot is never a public projection.
use super::{Models, credentials, persistence, selection};
use crate::{ConfigurationError, Result};
use serde_json::Value;

/// Configuration and key are selected under one lock from one immutable version.
/// Deliberately not Debug/Serialize: credentials must not enter HTTP or logs.
pub struct ModelBinding {
    pub revision: u64,
    pub model: Value,
    pub provider: Value,
    credential: Option<String>,
}
impl ModelBinding {
    pub fn with_credential<T>(&self, action: impl FnOnce(Option<&str>) -> T) -> T {
        action(self.credential.as_deref())
    }
}
impl Models {
    /// Discovery credentials are bound to an exact configured loopback endpoint.
    pub fn local_key(&self, name: &str, base: &str) -> Result<Option<String>> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| ConfigurationError::PrivateFile)?;
        if let Some(root) = &self.root {
            *state = persistence::load(root)?;
        }
        let index = selection::index(&state.catalog, "providers", name)?;
        let provider = &state.catalog["providers"][index];
        if !local_endpoint(base)
            || provider["base_url"]
                .as_str()
                .map(|s| s.trim_end_matches('/'))
                != Some(base.trim_end_matches('/'))
            || provider["enabled"] == false
            || !compatible(provider)
        {
            return Err(ConfigurationError::Invalid(
                "本地服务地址与保存的接口不匹配",
            ));
        }
        if provider["api_key_configured"] != true {
            return Ok(None);
        }
        let bytes = credentials::read(
            state
                .root
                .as_deref()
                .ok_or(ConfigurationError::PrivateFile)?,
            name,
        )?;
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| ConfigurationError::PrivateFile)
    }

    pub fn bind_enabled(&self, name: &str) -> Result<ModelBinding> {
        self.binding(name, false)
    }
    pub fn bind_local_diagnostic(&self, name: &str) -> Result<ModelBinding> {
        self.binding(name, true)
    }
    fn binding(&self, name: &str, local_test: bool) -> Result<ModelBinding> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| ConfigurationError::PrivateFile)?;
        if let Some(root) = &self.root {
            *state = persistence::load(root)?;
        }
        let index = selection::index(&state.catalog, "models", name)?;
        let model = &state.catalog["models"][index];
        let provider_name = model["provider"].as_str().ok_or(ConfigurationError::Json)?;
        let index = selection::index(&state.catalog, "providers", provider_name)?;
        let provider = &state.catalog["providers"][index];
        if provider["enabled"] == false
            || if local_test {
                !compatible(provider)
                    || !local_endpoint(provider["base_url"].as_str().unwrap_or_default())
            } else {
                model["enabled"] == false
            }
        {
            return Err(ConfigurationError::Invalid("model or provider is disabled"));
        }
        let credential = if provider["api_key_configured"].as_bool() == Some(true) {
            let root = state
                .root
                .as_deref()
                .ok_or(ConfigurationError::PrivateFile)?;
            Some(
                String::from_utf8(credentials::read(root, provider_name)?)
                    .map_err(|_| ConfigurationError::PrivateFile)?,
            )
        } else {
            None
        };
        Ok(ModelBinding {
            revision: state.revision,
            model: model.clone(),
            provider: provider.clone(),
            credential,
        })
    }
}

pub(super) fn compatible(p: &Value) -> bool {
    matches!(
        p["api"].as_str(),
        Some("openai_compatible" | "openai_transcription" | "openai_speech")
    )
}
pub fn local_endpoint(base: &str) -> bool {
    let Ok(uri) = base.parse::<http::Uri>() else {
        return false;
    };
    matches!(uri.scheme_str(), Some("http" | "https"))
        && matches!(uri.host(), Some("127.0.0.1" | "localhost" | "[::1]"))
        && uri
            .authority()
            .is_some_and(|a| !a.as_str().contains('@') && uri.port_u16().is_some_and(|p| p > 0))
        && matches!(uri.path(), "/v1" | "/v1/")
        && uri.query().is_none()
        && !base.contains(['#', '\\'])
}

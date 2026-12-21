// SPDX-License-Identifier: AGPL-3.0-only
//! A single immutable provider snapshot per recall. Configuration changes publish
//! only after probing the candidate and committing the private configuration.
use crate::{ModelRuntime, embedding::HistoryEncoder, transport};
use exoharness_configuration::{
    ConfigurationError,
    embedding::{Binding, Device, Provider},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{Arc, RwLock},
    time::Duration,
};
use tokio::sync::{Mutex, Semaphore};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryError {
    Config,
    Conflict,
    Busy,
    InvalidLocal,
    Gpu,
    InvalidApi,
    Auth,
    Endpoint,
    Dimensions,
    Response,
}
type Result<T> = std::result::Result<T, HistoryError>;
use HistoryError as E;

pub(crate) struct Providers {
    active: RwLock<Option<Arc<HistoryProvider>>>,
    change: Mutex<()>,
    initialized: std::sync::atomic::AtomicBool,
    requests: Arc<Semaphore>,
}
impl Default for Providers {
    fn default() -> Self {
        Self {
            active: Default::default(),
            change: Default::default(),
            initialized: Default::default(),
            requests: Arc::new(Semaphore::new(4)),
        }
    }
}
pub struct HistoryProvider {
    binding: Binding,
    local: Option<HistoryEncoder>,
    revision: String,
    client: reqwest::Client,
    requests: Arc<Semaphore>,
}
impl HistoryProvider {
    pub fn is_remote(&self) -> bool {
        self.local.is_none()
    }
    pub fn revision(&self) -> &str {
        &self.revision
    }
    pub async fn encode(self: &Arc<Self>, texts: Vec<String>) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty()
            || texts.len() > 5
            || texts
                .iter()
                .any(|t| t.trim().is_empty() || t.chars().count() > 1024)
        {
            return Err(E::Response);
        }
        let permit = self
            .requests
            .clone()
            .try_acquire_owned()
            .map_err(|_| E::Busy)?;
        match &self.binding.provider {
            Provider::Local { .. } => {
                let this = self.clone();
                tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    let e = this.local.as_ref().ok_or(E::InvalidLocal)?;
                    texts.iter().map(|s| e.embed(s).ok_or(E::Busy)).collect()
                })
                .await
                .map_err(|_| E::InvalidLocal)?
            }
            Provider::Api { endpoint, model } => {
                let mut req = self
                    .client
                    .post(endpoint)
                    .timeout(Duration::from_millis(1450))
                    .json(&json!({"model":model,"input":texts,"encoding_format":"float"}));
                if let Some(key) = &self.binding.key {
                    req = req.bearer_auth(key);
                }
                let res = transport::checked(req).await.map_err(|e| match e.status {
                    Some(401 | 403) => E::Auth,
                    _ => E::Endpoint,
                })?;
                let data = transport::json_response(res, 512 * 1024)
                    .await
                    .map_err(|_| E::Response)?;
                vectors(&data, texts.len())
            }
        }
    }
}
fn vectors(data: &Value, count: usize) -> Result<Vec<Vec<f32>>> {
    let rows = data["data"]
        .as_array()
        .filter(|a| a.len() == count)
        .ok_or(E::Response)?;
    let mut out = vec![None; count];
    for row in rows {
        let idx = row["index"]
            .as_u64()
            .filter(|i| *i < count as u64)
            .ok_or(E::Response)? as usize;
        let values = row["embedding"].as_array().ok_or(E::Response)?;
        if values.len() != 1024 {
            return Err(E::Dimensions);
        }
        let mut vector = values
            .iter()
            .map(|x| x.as_f64().map(|x| x as f32).ok_or(E::Response))
            .collect::<Result<Vec<_>>>()?;
        let norm = vector.iter().map(|x| x * x).sum::<f32>().sqrt();
        if !norm.is_finite() || norm < 1e-6 {
            return Err(E::Response);
        }
        vector.iter_mut().for_each(|x| *x /= norm);
        if out[idx].replace(vector).is_some() {
            return Err(E::Response);
        }
    }
    out.into_iter().collect::<Option<_>>().ok_or(E::Response)
}
fn validate(provider: &Provider, key: Option<&str>) -> Result<()> {
    match provider {
        Provider::Local { directory, .. } => {
            if !directory.is_absolute() || directory.as_os_str().len() > 4096 || key.is_some() {
                return Err(E::InvalidLocal);
            }
        }
        Provider::Api { endpoint, model } => {
            let url = reqwest::Url::parse(endpoint).map_err(|_| E::InvalidApi)?;
            let local = matches!(url.host_str(), Some("127.0.0.1" | "[::1]" | "localhost"));
            if !(url.scheme() == "https" || local && url.scheme() == "http")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || endpoint.len() > 2048
                || !url.path().ends_with("/embeddings")
                || model.trim().is_empty()
                || model.len() > 256
                || model.chars().any(char::is_control)
                || key.is_some_and(|s| {
                    s.len() > 8192 || s.is_empty() || !s.bytes().all(|c| c.is_ascii_graphic())
                })
            {
                return Err(E::InvalidApi);
            }
        }
    }
    Ok(())
}
impl ModelRuntime {
    async fn read_history(&self) -> Result<Binding> {
        let models = self.models.clone();
        tokio::task::spawn_blocking(move || models.history_binding())
            .await
            .map_err(|_| E::Config)?
            .map_err(|_| E::Config)
    }
    fn active_history(&self) -> Option<Arc<HistoryProvider>> {
        self.history.active.read().ok()?.clone()
    }
    pub async fn history_configuration(&self) -> Result<Value> {
        let models = self.models.clone();
        let binding = tokio::task::spawn_blocking(move || models.history_settings())
            .await
            .map_err(|_| E::Config)?
            .map_err(|_| E::Config)?;
        let ready = self
            .active_history()
            .is_some_and(|p| p.binding.revision == binding.revision);
        Ok(
            json!({"provider":binding.provider,"revision":binding.revision,"api_key_configured":binding.has_key(),"saved_api":binding.api(),"dimensions":1024,"ready":ready,"default_directory":exoharness_configuration::embedding::default_directory()}),
        )
    }
    async fn prepare_history(&self, binding: Binding) -> Result<HistoryProvider> {
        validate(&binding.provider, binding.key.as_deref())?;
        let (local, revision) = match binding.provider.clone() {
            Provider::Api { endpoint, model } => {
                let revision = format!(
                    "openai-embeddings-v1-{:x}",
                    Sha256::digest(format!("{endpoint}\0{model}"))
                );
                (None, revision)
            }
            Provider::Local {
                directory,
                device,
                gpu_id,
            } => {
                let library = std::env::var_os("EXOHARNESS_HISTORY_ORT").ok_or(E::InvalidLocal)?;
                let gpu = (device == Device::Gpu).then_some(gpu_id);
                let encoder = tokio::task::spawn_blocking(move || {
                    if !directory.join("bge.onnx").is_file()
                        || !directory.join("vocab.txt").is_file()
                    {
                        return Err(E::InvalidLocal);
                    }
                    HistoryEncoder::load_device(&directory, Path::new(&library), gpu).ok_or(
                        if gpu.is_some() {
                            E::Gpu
                        } else {
                            E::InvalidLocal
                        },
                    )
                })
                .await
                .map_err(|_| E::InvalidLocal)??;
                if encoder.dimensions != 1024 {
                    return Err(E::Dimensions);
                }
                let revision = encoder.revision.clone();
                (Some(encoder), revision)
            }
        };
        Ok(HistoryProvider {
            binding,
            local,
            revision,
            client: self.client.clone(),
            requests: self.history.requests.clone(),
        })
    }
    pub async fn history_provider(&self) -> Option<Arc<HistoryProvider>> {
        if let Some(p) = self.active_history() {
            return Some(p);
        }
        let _lock = self.history.change.lock().await;
        if let Some(p) = self.active_history() {
            return Some(p);
        }
        // A missing device or bad model must not reload weights for every prompt.
        // Explicit Test / Save can always revalidate after a repair.
        if self
            .history
            .initialized
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return None;
        }
        let loaded = match self.read_history().await {
            Ok(b) => self.prepare_history(b).await,
            Err(e) => Err(e),
        };
        self.history
            .initialized
            .store(true, std::sync::atomic::Ordering::Release);
        let provider = Arc::new(loaded.ok()?);
        *self.history.active.write().ok()? = Some(provider.clone());
        Some(provider)
    }
    pub async fn configure_history(
        self: &Arc<Self>,
        provider: Provider,
        key: Option<String>,
        clear_key: bool,
        expected: u64,
        save: bool,
    ) -> Result<Value> {
        let _lock = self.history.change.try_lock().map_err(|_| E::Busy)?;
        let models = self.models.clone();
        let (provider, key) = tokio::task::spawn_blocking(move || {
            let old = models.history_settings().map_err(|_| E::Config)?;
            if expected != old.revision {
                return Err(E::Conflict);
            }
            let key = match (key, clear_key) {
                (Some(_), true) => return Err(E::InvalidApi),
                (None, false) => models
                    .history_api_key(&old, &provider)
                    .map_err(|_| E::Config)?,
                (key, _) => key,
            };
            Ok((provider, key))
        })
        .await
        .map_err(|_| E::Config)??;
        let candidate = Arc::new(
            self.prepare_history(Binding {
                provider,
                key,
                revision: expected,
            })
            .await?,
        );
        let start = std::time::Instant::now();
        candidate
            .encode(vec![
                "历史检索连接测试".into(),
                "Embedding diagnostic".into(),
            ])
            .await?;
        let elapsed = start.elapsed().as_millis();
        if save {
            let runtime = self.clone();
            let mut candidate = Arc::try_unwrap(candidate).map_err(|_| E::Busy)?;
            // Keep the atomic write and publication together even on client disconnect.
            tokio::task::spawn_blocking(move || {
                let revision = runtime
                    .models
                    .persist_history_binding(&candidate.binding)
                    .map_err(|e| {
                        if matches!(e, ConfigurationError::Conflict) {
                            E::Conflict
                        } else {
                            E::Config
                        }
                    })?;
                candidate.binding.revision = revision;
                let previous = runtime
                    .history
                    .active
                    .write()
                    .map_err(|_| E::Config)?
                    .replace(Arc::new(candidate));
                drop(previous);
                Ok::<_, E>(())
            })
            .await
            .map_err(|_| E::Config)??;
        }
        let mut view = self.history_configuration().await?;
        view["probe_ms"] = json!(elapsed);
        Ok(view)
    }
}

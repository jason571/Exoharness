// SPDX-License-Identifier: AGPL-3.0-only
//! Independent history provider selection. Its credential never enters the model catalog.
use super::{Models, persistence};
use crate::{ConfigurationError as Error, Result, files};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Provider {
    Local {
        directory: PathBuf,
        device: Device,
        #[serde(default)]
        gpu_id: u16,
    },
    Api {
        endpoint: String,
        model: String,
    },
}
#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    Cpu,
    Gpu,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistorySettings {
    pub revision: u64,
    pub provider: Provider,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_api: Option<Provider>,
    secret: Option<String>,
}
impl HistorySettings {
    pub fn api(&self) -> Option<&Provider> {
        match &self.provider {
            api @ Provider::Api { .. } => Some(api),
            Provider::Local { .. } => self.saved_api.as_ref(),
        }
    }
    pub fn has_key(&self) -> bool {
        self.secret.is_some()
    }
}
pub struct Binding {
    pub revision: u64,
    pub provider: Provider,
    pub key: Option<String>,
}
pub fn default_directory() -> PathBuf {
    std::env::var_os("EXOHARNESS_HISTORY_MODEL")
        .map(PathBuf::from)
        .unwrap_or_default()
}
impl Models {
    pub fn history_settings(&self) -> Result<HistorySettings> {
        let fallback = || HistorySettings {
            revision: 0,
            provider: Provider::Local {
                directory: default_directory(),
                device: Device::Cpu,
                gpu_id: 0,
            },
            saved_api: None,
            secret: None,
        };
        let Some(root) = self.root.as_ref() else {
            return Ok(fallback());
        };
        let path = root.join("embedding-current.json");
        if !path.try_exists().map_err(|_| Error::PrivateFile)? {
            return Ok(fallback());
        }
        let ptr: HistorySettings =
            serde_json::from_value(files::json(&path)?).map_err(|_| Error::Json)?;
        if ptr.saved_api.is_some()
            && !matches!(
                (&ptr.provider, &ptr.saved_api),
                (Provider::Local { .. }, Some(Provider::Api { .. }))
            )
        {
            return Err(Error::Json);
        }
        if let Some(name) = &ptr.secret
            && (ptr.api().is_none()
                || name.len() != 64
                || !name.bytes().all(|c| c.is_ascii_hexdigit()))
        {
            return Err(Error::PrivateFile);
        }
        Ok(ptr)
    }
    // Dormant credentials stay on disk, even during local inference and startup.
    pub fn history_api_key(
        &self,
        settings: &HistorySettings,
        target: &Provider,
    ) -> Result<Option<String>> {
        let (
            Some(Provider::Api {
                endpoint: saved, ..
            }),
            Provider::Api { endpoint, .. },
            Some(name),
        ) = (settings.api(), target, &settings.secret)
        else {
            return Ok(None);
        };
        if saved != endpoint {
            return Ok(None);
        }
        let dir = self
            .root
            .as_ref()
            .ok_or(Error::PrivateFile)?
            .join("embedding-keys");
        files::private(&dir, true)?;
        String::from_utf8(files::read(&dir.join(name), 8192)?)
            .map(Some)
            .map_err(|_| Error::PrivateFile)
    }
    pub fn history_binding(&self) -> Result<Binding> {
        let settings = self.history_settings()?;
        Ok(Binding {
            key: self.history_api_key(&settings, &settings.provider)?,
            revision: settings.revision,
            provider: settings.provider,
        })
    }
    pub fn persist_history_binding(&self, candidate: &Binding) -> Result<u64> {
        let root = self.root.as_ref().ok_or(Error::PrivateFile)?;
        let _lock = persistence::lock(root)?;
        let old = self.history_settings()?;
        if old.revision != candidate.revision {
            return Err(Error::Conflict);
        }
        let revision = old.revision.checked_add(1).ok_or(Error::Conflict)?;
        let local = matches!(candidate.provider, Provider::Local { .. });
        let saved_api = if local { old.api().cloned() } else { None };
        let secret = if local {
            if candidate.key.is_some() {
                return Err(Error::PrivateFile);
            }
            old.secret.clone()
        } else if let Some(key) = &candidate.key {
            if key.is_empty()
                || key.len() > 8192
                || !matches!(candidate.provider, Provider::Api { .. })
            {
                return Err(Error::PrivateFile);
            }
            let dir = root.join("embedding-keys");
            persistence::directory(&dir)?;
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).map_err(|_| Error::PrivateFile)?;
            let name: String = bytes.iter().map(|x| format!("{x:02x}")).collect();
            persistence::write(&dir.join(&name), key.as_bytes())?;
            fs::File::open(&dir)
                .and_then(|f| f.sync_all())
                .map_err(|_| Error::PrivateFile)?;
            Some(name)
        } else {
            None
        };
        let ptr = HistorySettings {
            saved_api,
            revision,
            provider: candidate.provider.clone(),
            secret,
        };
        let mut tmp = tempfile::NamedTempFile::new_in(root).map_err(|_| Error::PrivateFile)?;
        serde_json::to_writer(&mut tmp, &ptr).map_err(|_| Error::Json)?;
        tmp.as_file().sync_all().map_err(|_| Error::PrivateFile)?;
        tmp.persist(root.join("embedding-current.json"))
            .map_err(|_| Error::PrivateFile)?;
        fs::File::open(root)
            .and_then(|f| f.sync_all())
            .map_err(|_| Error::PrivateFile)?;
        if let Some(name) = old.secret.filter(|name| Some(name) != ptr.secret.as_ref()) {
            // All active calls already own their immutable in-memory credential.
            let _ = fs::remove_file(root.join("embedding-keys").join(name));
        }
        Ok(revision)
    }
}

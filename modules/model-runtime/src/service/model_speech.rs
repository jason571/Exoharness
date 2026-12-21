// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Callable speech configurations share the runtime lifecycle and revision fence.
use super::ModelRuntime;
use crate::{
    CancellationToken, ErrorKind, SynthesizedAudio,
    errors::{ModelError, Result},
};

#[derive(Clone)]
pub struct SpeechModel {
    pub name: String,
    pub kind: String,
    pub revision: u64,
    pub is_default: bool,
    pub audio_extension: String,
}
impl ModelRuntime {
    pub fn speech_models(&self) -> Result<Vec<SpeechModel>> {
        let (catalog, revision) = self
            .models
            .versioned_catalog()
            .map_err(|_| ModelError::new(ErrorKind::Configuration))?;
        Ok(Self::speech_models_from_catalog(&catalog, revision))
    }

    /// Project only metadata from one validated configuration snapshot.
    /// Every invocation still resolves an enabled binding and checks its revision.
    pub fn speech_models_from_catalog(
        catalog: &serde_json::Value,
        revision: u64,
    ) -> Vec<SpeechModel> {
        let providers = catalog["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["enabled"] == true)
            .filter_map(|p| Some((p["name"].as_str()?, p["api"].as_str()?)))
            .collect::<std::collections::BTreeMap<_, _>>();
        catalog["models"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|m| m["enabled"] == true)
            .filter_map(|model| {
                let name = model["name"].as_str()?;
                let kind = model["model_type"].as_str()?;
                let api = *providers.get(model["provider"].as_str()?)?;
                if !matches!(
                    (kind, api),
                    ("tts", "volcengine_tts_sse" | "openai_speech")
                        | ("asr", "openai_transcription")
                ) {
                    return None;
                }
                Some(SpeechModel {
                    name: name.into(),
                    kind: kind.into(),
                    revision,
                    is_default: catalog["default_models"][kind] == name,
                    audio_extension: model["tts"]["audio_format"]
                        .as_str()
                        .unwrap_or("mp3")
                        .into(),
                })
            })
            .collect()
    }
    pub async fn synthesize(
        &self,
        name: &str,
        revision: u64,
        text: &str,
        cancel: CancellationToken,
    ) -> Result<SynthesizedAudio> {
        if text.trim().is_empty() || text.len() > self.policy.request_bytes {
            return Err(ModelError::new(ErrorKind::InvalidRequest));
        }
        tokio::select! { biased;
            _=cancel.cancelled()=>Err(ModelError::new(ErrorKind::Cancelled)),
            _=self.shutdown.cancelled()=>Err(ModelError::new(ErrorKind::Cancelled)),
            result=tokio::time::timeout(self.policy.timeout,async {
                let _admission=self.admission.clone().try_acquire_owned().map_err(|_|ModelError::new(ErrorKind::Busy))?;
                let _active=self.active.clone().acquire_owned().await.map_err(|_|ModelError::new(ErrorKind::Busy))?;
                let binding=self.bind(name).await?;
                if binding.revision!=revision { return Err(ModelError::new(ErrorKind::Configuration)); }
                crate::synthesis::run(&self.client,&binding,text,self.policy.request_bytes,self.policy.response_bytes).await
            })=>result.unwrap_or_else(|_|Err(ModelError::new(ErrorKind::Timeout))),
        }
    }
    pub async fn transcribe_revision(
        &self,
        name: &str,
        revision: u64,
        audio: Vec<u8>,
        mime: &str,
        cancel: CancellationToken,
    ) -> Result<String> {
        crate::transcription::format(mime)?;
        if audio.is_empty() || audio.len() > crate::MAX_AUDIO_BYTES {
            return Err(ModelError::new(ErrorKind::InvalidRequest));
        }
        tokio::select! { biased;
            _=cancel.cancelled()=>Err(ModelError::new(ErrorKind::Cancelled)),
            _=self.shutdown.cancelled()=>Err(ModelError::new(ErrorKind::Cancelled)),
            result=tokio::time::timeout(self.policy.timeout,async {
                let _admission=self.admission.clone().try_acquire_owned().map_err(|_|ModelError::new(ErrorKind::Busy))?;
                let _active=self.active.clone().acquire_owned().await.map_err(|_|ModelError::new(ErrorKind::Busy))?;
                let binding=self.bind(name).await?;
                if binding.revision!=revision { return Err(ModelError::new(ErrorKind::Configuration)); }
                crate::transcription::run(&self.client,&binding,audio,mime,self.policy.response_bytes.min(64*1024)).await
            })=>result.unwrap_or_else(|_|Err(ModelError::new(ErrorKind::Timeout))),
        }
    }
}

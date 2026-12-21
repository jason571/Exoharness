// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! File handles and signed URLs are transport-only. Never derive media from model text.
use crate::adapters::WireRequest;
use crate::{
    ChatRequest, ErrorKind, Message,
    errors::{ModelError, Result},
};
use exoharness_configuration::ModelBinding;
use serde_json::{Value, json};

pub struct VisualInput {
    pub message: usize,
    pub urls: Vec<VisualUrl>,
}
pub enum VisualUrl {
    Image(String),
    Video(String),
    /// An approved image from the private artifact store, opened at offset zero.
    ImageFile {
        file: std::fs::File,
        size: u64,
        mime_type: String,
    },
}
impl VisualInput {
    pub(crate) fn apply(
        self,
        binding: &ModelBinding,
        request: &ChatRequest,
        wire: &mut WireRequest,
    ) -> Result<()> {
        let invalid = || {
            ModelError::new(ErrorKind::InvalidRequest)
                .with_response_diagnostic("visual_input_unavailable")
        };
        let Some(Message::User { text }) = request.messages.get(self.message) else {
            return Err(invalid());
        };
        if binding.provider["api"] != "openai_compatible" || !(1..=8).contains(&self.urls.len()) {
            return Err(invalid());
        }
        let mut parts = vec![json!({"type":"text","text":text})];
        let direct = binding.model["image_transport"] == "multipart";
        for source in self.urls {
            let (kind, url) = match source {
                VisualUrl::ImageFile {
                    file,
                    size,
                    mime_type,
                } if direct && binding.model["image_input"] == true => {
                    let extension = match mime_type.as_str() {
                        "image/jpeg" => "jpg",
                        "image/png" => "png",
                        "image/webp" => "webp",
                        "image/gif" => "gif",
                        _ => return Err(invalid()),
                    };
                    if !(1..=5 * 1024 * 1024).contains(&size) {
                        return Err(invalid());
                    }
                    // Ignore user filenames and assistant-supplied field references.
                    let name = format!("file_{}", wire.files.len());
                    let part = reqwest::multipart::Part::stream_with_length(
                        tokio::fs::File::from_std(file),
                        size,
                    )
                    .file_name(format!("{name}.{extension}"))
                    .mime_str(&mime_type)
                    .map_err(|_| invalid())?;
                    parts.push(json!({"type":"image_url","image_url":{"url":format!("attachment://{name}")}}));
                    wire.files.push((name, part));
                    continue;
                }
                VisualUrl::Image(url) if !direct && binding.model["image_input"] == true => {
                    ("image_url", url)
                }
                VisualUrl::Video(url) if binding.model["video_input"] == true => ("video_url", url),
                _ => return Err(invalid()),
            };
            let parsed = reqwest::Url::parse(&url).map_err(|_| invalid())?;
            if !matches!(parsed.scheme(), "https" | "http")
                || !parsed.username().is_empty()
                || parsed.password().is_some()
                || parsed.fragment().is_some()
            {
                return Err(invalid());
            }
            parts.push(json!({"type":kind,(kind):{"url":url}}));
        }
        wire.body["messages"][self.message]["content"] = Value::Array(parts);
        Ok(())
    }
}

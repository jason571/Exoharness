// SPDX-License-Identifier: AGPL-3.0-only
//! OpenAI-compatible, non-streaming speech. Diagnostics use this exact path.
use super::SynthesizedAudio;
use crate::{
    ErrorKind,
    errors::{ModelError, Result},
    transport,
};
use exoharness_configuration::ModelBinding;
use serde_json::json;

pub(super) async fn run(
    client: &reqwest::Client,
    binding: &ModelBinding,
    text: &str,
    request_limit: usize,
    response_limit: usize,
) -> Result<SynthesizedAudio> {
    let settings = &binding.model["tts"];
    let format = settings["audio_format"]
        .as_str()
        .ok_or_else(|| ModelError::new(ErrorKind::Configuration))?;
    let payload = json!({
        "model": binding.model["model_id"],
        "input": text,
        "voice": settings["speaker"],
        "response_format": format
    });
    let body =
        serde_json::to_vec(&payload).map_err(|_| ModelError::new(ErrorKind::InvalidRequest))?;
    if body.len() > request_limit {
        return Err(ModelError::new(ErrorKind::InvalidRequest));
    }
    let url = crate::adapters::base(binding, "/audio/speech")?;
    let request = client
        .post(url)
        .header("content-type", "application/json")
        .body(body);
    let request = binding.with_credential(|key| match key {
        Some(k) => request.bearer_auth(k),
        None => request,
    });
    let response = transport::checked(request).await?;
    let mime = response
        .headers()
        .get("content-type")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim();
    if !matches!(
        (format, mime),
        ("wav", "audio/wav" | "audio/x-wav" | "audio/wave")
            | ("mp3", "audio/mpeg" | "audio/mp3")
            | (_, "application/octet-stream")
    ) {
        return Err(ModelError::new(ErrorKind::InvalidResponse));
    }
    let bytes = transport::read(response, response_limit).await?;
    if !match format {
        "wav" => wav(&bytes),
        "mp3" => mp3(&bytes),
        _ => false,
    } {
        return Err(ModelError::new(ErrorKind::InvalidResponse));
    }
    Ok(SynthesizedAudio {
        bytes,
        extension: format.into(),
    })
}
fn wav(data: &[u8]) -> bool {
    if !data.starts_with(b"RIFF") || data.get(8..12) != Some(b"WAVE") {
        return false;
    }
    let total = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
    if total != data.len() - 8 {
        return false;
    }
    let mut rest = &data[12..];
    let mut format = false;
    while rest.len() >= 8 {
        let n = u32::from_le_bytes(rest[4..8].try_into().unwrap()) as usize;
        if n > rest.len() - 8 {
            return false;
        }
        match &rest[..4] {
            b"fmt " => format = n >= 16,
            b"data" => return format && n > 0,
            _ => {}
        }
        let Some(next) = rest.get(8 + n + n % 2..) else {
            return false;
        };
        rest = next;
    }
    false
}
fn mp3(data: &[u8]) -> bool {
    let mut start = 0;
    if data.starts_with(b"ID3") {
        let Some(size) = data.get(6..10) else {
            return false;
        };
        if size.iter().any(|b| *b > 127) {
            return false;
        }
        start = 10 + size.iter().fold(0usize, |n, b| n * 128 + *b as usize);
    }
    let Some(frame) = data.get(start..).filter(|b| b.len() >= 4) else {
        return false;
    };
    let version = (frame[1] >> 3) & 3;
    let rate = (frame[2] >> 2) & 3;
    let index = (frame[2] >> 4) as usize;
    if frame[0] != 255
        || frame[1] & 0xe6 != 0xe2
        || version == 1
        || rate == 3
        || index == 0
        || index == 15
    {
        return false;
    }
    let bitrate = if version == 3 {
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ]
    } else {
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
    }[index];
    let hz = [44100, 48000, 32000][rate as usize] / [4, 0, 2, 1][version as usize];
    let samples = if version == 3 { 144000 } else { 72000 };
    frame.len() >= samples * bitrate / hz + ((frame[2] >> 1) & 1) as usize
}

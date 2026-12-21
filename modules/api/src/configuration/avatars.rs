// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use super::ConfigurationState;
use crate::{auth, errors::ApiError};
use axum::{
    Extension,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde_json::Value;
use std::{collections::VecDeque, io::Cursor, sync::Mutex};

#[derive(Default, serde::Deserialize)]
pub(super) struct Options {
    preview: Option<String>,
}

// Content-addressed IDs are immutable. Keep the bounded preview cache local
// to the router and check access before looking up a cached derivative.
#[derive(Default)]
pub(super) struct PreviewCache(Mutex<VecDeque<(String, Vec<u8>)>>);

impl PreviewCache {
    fn get(&self, id: &str) -> Option<Vec<u8>> {
        self.0
            .lock()
            .ok()?
            .iter()
            .find(|entry| entry.0 == id)
            .map(|entry| entry.1.clone())
    }
    fn insert(&self, id: String, bytes: &[u8]) {
        if let Ok(mut entries) = self.0.lock() {
            if entries.iter().any(|entry| entry.0 == id) {
                return;
            }
            if entries.len() >= 64 {
                entries.pop_front();
            }
            entries.push_back((id, bytes.to_vec()));
        }
    }
}

fn thumbnail(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() <= 32 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(48 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = image::ImageDecoder::orientation(&mut decoder).ok()?;
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    // Match the existing centered, square object-fit:cover presentation.
    let side = image.width().min(image.height());
    let tile = image.crop_imm(
        (image.width() - side) / 2,
        (image.height() - side) / 2,
        side,
        side,
    );
    let small = tile.thumbnail(192, 192).to_rgba8();
    let mut result = Cursor::new(Vec::new());
    if small.pixels().any(|pixel| pixel.0[3] != 255) {
        small.write_to(&mut result, image::ImageFormat::Png).ok()?;
    } else {
        let rgb = image::DynamicImage::ImageRgba8(small).into_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut result, 88)
            .encode_image(&rgb)
            .ok()?;
    }
    let data = result.into_inner();
    (data.len() < bytes.len()).then_some(data)
}

fn preview_response(bytes: Vec<u8>) -> (String, Vec<u8>) {
    let mime = if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else {
        "image/jpeg"
    };
    (mime.into(), bytes)
}

pub(super) async fn avatar(
    State(state): State<ConfigurationState>,
    Path(id): Path<String>,
    Query(options): Query<Options>,
    Extension(principal): Extension<auth::Principal>,
) -> Result<Response, ApiError> {
    if !state.management
        && !super::profiles::user_profiles(&state, &principal)
            .await?
            .options
            .iter()
            .any(|profile| {
                profile.pointer("/avatar/asset_id").and_then(Value::as_str) == Some(id.as_str())
            })
    {
        return Err(ApiError(StatusCode::NOT_FOUND, "not_found", "未找到该头像"));
    }
    let (kind, bytes) = super::assistant_writes::work(state, move |s| {
        let preview = options.preview.as_deref() == Some("1");
        if preview && let Some(bytes) = s.avatar_previews.get(&id) {
            return Ok(preview_response(bytes));
        }
        let (kind, bytes) = s
            .assistants
            .avatar(&id)
            .ok_or(exoharness_configuration::ConfigurationError::NotFound)?;
        if preview
            && matches!(kind.as_str(), "image/png" | "image/jpeg")
            && let Some(small) = thumbnail(&bytes)
        {
            s.avatar_previews.insert(id, &small);
            return Ok(preview_response(small));
        }
        Ok((kind, bytes))
    })
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
#[path = "../../tests/unit/agent_avatars.rs"]
mod tests;

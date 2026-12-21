// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only

//! Only shared static files are cacheable. Account HTML and APIs stay outside this path.
use axum::{
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use flate2::{Compression, write::GzEncoder};
use sha2::{Digest, Sha256};
use std::{io::Write, sync::OnceLock};

struct Asset {
    mime: &'static str,
    raw: &'static [u8],
    gzip: Option<Vec<u8>>,
    etag: String,
}

impl Asset {
    fn new(mime: &'static str, raw: &'static [u8]) -> Self {
        let gzip = if mime == "image/jpeg" {
            None
        } else {
            let mut writer = GzEncoder::new(Vec::new(), Compression::fast());
            writer.write_all(raw).and_then(|()| writer.finish()).ok()
        };
        Self {
            mime,
            raw,
            gzip,
            etag: format!("W/\"{:x}\"", Sha256::digest(raw)),
        }
    }

    fn respond(&'static self, headers: &HeaderMap) -> Response {
        let unchanged = tokens(headers, header::IF_NONE_MATCH)
            .any(|value| value == "*" || value.trim_start_matches("W/") == &self.etag[2..]);
        let mut response = if unchanged {
            StatusCode::NOT_MODIFIED.into_response()
        } else if let Some(compressed) = self.gzip.as_deref().filter(|_| accepts_gzip(headers)) {
            ([(header::CONTENT_ENCODING, "gzip")], compressed).into_response()
        } else {
            self.raw.into_response()
        };
        let fields = response.headers_mut();
        fields.insert(header::CONTENT_TYPE, self.mime.parse().unwrap());
        fields.insert(header::VARY, "Accept-Encoding".parse().unwrap());
        fields.insert(header::ETAG, self.etag.parse().unwrap());
        fields.insert(
            header::CACHE_CONTROL,
            if self.mime == "image/jpeg" {
                "public, max-age=86400"
            } else {
                "public, no-cache"
            }
            .parse()
            .unwrap(),
        );
        response
    }
}

fn tokens(headers: &HeaderMap, name: header::HeaderName) -> impl Iterator<Item = &str> {
    headers
        .get_all(name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
    tokens(headers, header::ACCEPT_ENCODING).any(|part| {
        let mut parts = part.split(';').map(str::trim);
        parts.next().is_some_and(|v| v.eq_ignore_ascii_case("gzip"))
            && parts.all(|param| {
                param.split_once('=').is_some_and(|(k, v)| {
                    k.trim().eq_ignore_ascii_case("q")
                        && v.trim().parse::<f32>().is_ok_and(|q| q > 0.0 && q <= 1.0)
                })
            })
    })
}

macro_rules! embedded {
    ($mime:expr, $path:expr) => {{
        static FILE: OnceLock<Asset> = OnceLock::new();
        FILE.get_or_init(|| Asset::new($mime, include_bytes!($path)))
    }};
}

pub(super) fn serve(name: &str, headers: &HeaderMap) -> Option<Response> {
    const JS: &str = "text/javascript; charset=utf-8";
    // The bundled drawings have legacy .png filenames but contain JPEG data.
    macro_rules! assets {
        ($($pet:literal),+) => {
            match name {
                "management-theme.js" => embedded!(JS,"../../../../web/management-theme.js"),
                "evolution.js" => embedded!(JS,"../../../../web/evolution.js"),
                "models.css" => embedded!("text/css; charset=utf-8","../../../../web/models.css"),
                "models.js" => embedded!(JS,"../../../../web/models.js"),
                "evolution.css" => embedded!("text/css; charset=utf-8","../../../../web/evolution.css"),
                "auth.js" => embedded!(JS,"../../../../web/auth.js"),
                "users.js" => embedded!(JS,"../../../../web/users.js"),
                "agents.js" => embedded!(JS,"../../../../web/agents.js"),
                "management.css" => embedded!("text/css; charset=utf-8","../../../../web/management.css"),
                "management-theme.css" => embedded!("text/css; charset=utf-8","../../../../web/management-theme.css"),
                "agent-avatars-v1.jpg" => embedded!("image/jpeg","../../../../web/agent-avatars-v1.jpg"),
                "chat.js" => embedded!(JS,"../../../../web/chat.js"),
                "portal-settings.js" => embedded!(JS,"../../../../web/portal-settings.js"),
                "portal.css" => embedded!("text/css; charset=utf-8","../../../../web/portal.css"),
                "portal-orbit.svg" => embedded!("image/svg+xml","../../../../web/portal-orbit.svg"),
                "portal-theme.js" => embedded!(JS,"../../../../web/portal-theme.js"),
                "portal-auth.js" => embedded!(JS,"../../../../web/portal-auth.js"),
                "i18n.js" => embedded!(JS,"../../../../web/i18n.js"),
                "styles.css" => embedded!("text/css; charset=utf-8","../../../../web/styles.css"),
                $(
                    concat!("girl-", $pet, ".jpg") => embedded!("image/jpeg",concat!("../../../../web-console/src/pets/girl-", $pet, ".png")),
                    concat!("girl-", $pet, "-poses.jpg") => embedded!("image/jpeg",concat!("../../../../web-console/src/pets/girl-", $pet, "-poses.png")),
                    concat!("girl-", $pet, "-gen.jpg") => embedded!("image/jpeg",concat!("../../../../web-console/src/pets/girl-", $pet, "-gen.png")),
                )+
                _ => return None,
            }
        }
    }
    Some(assets!("mint", "ember", "night", "tide", "chip", "cotton").respond(headers))
}

#[cfg(test)]
#[path = "../../tests/unit/static_assets.rs"]
mod tests;

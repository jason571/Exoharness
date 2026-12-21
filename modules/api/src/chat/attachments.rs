// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Chat input files are persisted once; history and Trace retain references only.
use crate::errors::ApiError;
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::STANDARD};
use exoharness_artifacts::Artifacts;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs::File, io::Write};

// 64 MiB decoded aggregate plus Base64 expansion and bounded JSON metadata.
pub(super) const MAX_REQUEST_BYTES: usize = 96 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 64 * 1024 * 1024;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(rename = "type")]
    kind: String,
    name: String,
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    data: String,
    #[serde(default)]
    content: String,
    #[serde(default)]
    size: Option<u64>,
}
pub(super) struct Prepared {
    name: String,
    kind: String,
    file: Option<File>,
    text: Option<String>,
}
fn invalid(message: &'static str) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, "invalid_attachment", message)
}
pub(super) fn prepare(inputs: Vec<Value>, mut upload: Uploads) -> Result<Vec<Prepared>, ApiError> {
    if inputs.len() > 8 {
        return Err(invalid("一次最多添加8个附件"));
    }
    let mut total = 0usize;
    let mut names = std::collections::BTreeSet::new();
    let mut prepared = Vec::new();
    for (index, value) in inputs.into_iter().enumerate() {
        let input: Input =
            serde_json::from_value(value).map_err(|_| invalid("附件格式不正确，请重新添加文件"))?;
        if input.name.is_empty()
            || input.name.len() > 240
            || input.name.starts_with('.')
            || input
                .name
                .chars()
                .any(|c| c.is_control() || matches!(c, '/' | '\\' | '"' | ':' | '%' | '?' | '#'))
            || !names.insert(input.name.clone())
        {
            return Err(invalid("附件文件名不正确或重复，请重新添加文件"));
        }
        let limit: usize = match input.kind.as_str() {
            "audio" | "video" | "file" => 32 * 1024 * 1024,
            "image" => 5 * 1024 * 1024,
            "text" => 512 * 1024,
            _ => return Err(invalid("附件类型不支持")),
        };
        let _ = (input.mime_type, input.size);
        if let Some(binary) = upload.remove(&index) {
            if input.kind == "text" || !input.data.is_empty() || !input.content.is_empty() {
                return Err(invalid("附件类型或内容重复"));
            }
            total += binary.size;
            if binary.size > limit || total > MAX_TOTAL_BYTES {
                return Err(too_large());
            }
            prepared.push(Prepared {
                name: input.name,
                kind: input.kind,
                file: Some(binary.file),
                text: None,
            });
            continue;
        }
        let (bytes, text) = if input.kind == "text" {
            if !input.data.is_empty() {
                return Err(invalid("文字附件格式不正确"));
            }
            (input.content.as_bytes().to_vec(), Some(input.content))
        } else {
            if input.data.is_empty() || !input.content.is_empty() {
                return Err(invalid("附件内容未上传，请重新添加文件"));
            }
            if input.data.len() > limit.div_ceil(3) * 4 {
                return Err(too_large());
            }
            (
                STANDARD
                    .decode(input.data)
                    .map_err(|_| invalid("附件编码不正确，请重新添加文件"))?,
                None,
            )
        };
        total += bytes.len();
        if bytes.len() > limit || total > MAX_TOTAL_BYTES {
            return Err(too_large());
        }
        let file = if text.is_none() {
            if bytes.is_empty() {
                return Err(invalid("附件不能为空"));
            }
            let mut file = tempfile::tempfile().map_err(|_| unavailable())?;
            file.write_all(&bytes).map_err(|_| unavailable())?;
            Some(file)
        } else {
            None
        };
        prepared.push(Prepared {
            name: input.name,
            kind: input.kind,
            file,
            text,
        });
    }
    if !upload.is_empty() {
        return Err(invalid("附件与消息不匹配"));
    }
    Ok(prepared)
}
pub(super) fn too_large() -> ApiError {
    ApiError(
        StatusCode::PAYLOAD_TOO_LARGE,
        "attachments_too_large",
        "视频、音频或文件单个最多32 MiB，图片最多5 MiB；附件总大小最多64 MiB",
    )
}
pub(super) fn unavailable() -> ApiError {
    ApiError(
        StatusCode::SERVICE_UNAVAILABLE,
        "attachments_unavailable",
        "附件保存失败，本次没有调用模型或执行工具，请重新发送",
    )
}
pub(super) fn save(
    inputs: Vec<Prepared>,
    artifacts: &Artifacts,
    owner: &str,
    session: &str,
    run: &str,
) -> Result<Vec<Value>, ApiError> {
    inputs.into_iter().map(|input| {
        if let Some(text) = input.text {
            Ok(json!({"type":"text","name":input.name,"content":text,"size":text.len()}))
        } else {
            let saved = artifacts.publish_file(owner, session, run, &input.name, input.file.ok_or_else(unavailable)?).map_err(|_| unavailable())?;
            Ok(json!({"type":input.kind,"name":input.name,"mime_type":saved.artifact.content_type,"size":saved.artifact.size_bytes,"attachment_id":saved.artifact.id,"artifact_id":saved.artifact.id,"sha256":saved.artifact.sha256,"url":saved.url,"download_url":saved.download_url}))
        }
    }).collect()
}

use exoharness_contracts::model::{ChatRequest, Message};
use exoharness_model_runtime::{VisualInput, VisualUrl};
use sha2::{Digest, Sha256};
use std::sync::Arc;

pub(super) fn strip_visual_urls(file: &mut Value) {
    if matches!(file["type"].as_str(), Some("image" | "video"))
        && let Some(object) = file.as_object_mut()
    {
        object.remove("url");
        object.remove("download_url");
    }
}

pub(super) struct VisualModes {
    image: bool,
    video: bool,
    direct_images: bool,
}

impl VisualModes {
    pub fn from_model(model: &Value) -> Self {
        Self {
            image: model["image_input"] == true,
            video: model["video_input"] == true,
            direct_images: model["image_transport"] == "multipart",
        }
    }

    fn enabled(&self, kind: &str) -> bool {
        (self.image && kind == "image") || (self.video && kind == "video")
    }

    pub fn validate(&self, inputs: &[Prepared]) -> Result<(), ApiError> {
        use std::io::{Read, Seek};
        for item in inputs.iter().filter(|i| self.enabled(&i.kind)) {
            // Check container signatures before creating the Run. Never rely
            // on the browser-supplied MIME type or decode media in the host.
            let mut file = item.file.as_ref().ok_or_else(unavailable)?;
            let mut header = [0u8; 16];
            file.rewind().map_err(|_| unavailable())?;
            let n = file.read(&mut header).map_err(|_| unavailable())?;
            file.rewind().map_err(|_| unavailable())?;
            let h = &header[..n];
            let ext = item
                .name
                .rsplit('.')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let valid = match (item.kind.as_str(), ext.as_str()) {
                ("image", "jpg" | "jpeg") => h.starts_with(&[0xff, 0xd8, 0xff]),
                ("image", "png") => h.starts_with(b"\x89PNG\r\n\x1a\n"),
                ("image", "gif") => h.starts_with(b"GIF87a") || h.starts_with(b"GIF89a"),
                ("image", "webp") => h.starts_with(b"RIFF") && h.get(8..12) == Some(b"WEBP"),
                ("video", "mp4") => h.get(4..8) == Some(b"ftyp"),
                ("video", "webm") => h.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
                _ => false,
            };
            if !valid {
                return Err(invalid(
                    "请检查文件内容及扩展名。图片支持 JPEG、PNG、GIF、WebP，视频支持 MP4、WebM。",
                ));
            }
        }
        Ok(())
    }

    pub fn select(&self, saved: &[Value], prompt: &str) -> Option<VisualTurn> {
        let files: Vec<_> = saved
            .iter()
            .filter(|item| self.enabled(item["type"].as_str().unwrap_or_default()))
            .map(|item| {
                let transport = if self.direct_images && item["type"] == "image" {
                    "multipart"
                } else {
                    "signed_url"
                };
                json!({"transport":transport, "artifact_id":item["artifact_id"], "sha256":item["sha256"],
                "mime_type":item["mime_type"], "size":item["size"]})
            })
            .collect();
        (!files.is_empty()).then(|| VisualTurn {
            prompt_hash: Sha256::digest(prompt).into(),
            files,
        })
    }
}

pub(super) struct VisualTurn {
    prompt_hash: [u8; 32],
    files: Vec<Value>,
}

impl VisualTurn {
    pub async fn bind(
        &self,
        request: &ChatRequest,
        artifacts: &Arc<Artifacts>,
        owner: &str,
        run: &str,
    ) -> Option<(VisualInput, Value)> {
        // Additional runtime context and Skill instructions can follow the user.
        // Match the host's original turn, never the last wire role or a URL.
        let index = request.messages.iter().rposition(|message| {
            matches!(message, Message::User{text}
            if Sha256::digest(text).as_slice()==self.prompt_hash)
        })?;
        let artifacts = artifacts.clone();
        let (owner, run) = (owner.to_owned(), run.to_owned());
        let files = self.files.clone();
        let urls = tokio::task::spawn_blocking(move || {
            use std::time::{SystemTime, UNIX_EPOCH};
            let expires = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs() + 900;
            files
                .iter()
                .map(|item| {
                    let id = item["artifact_id"].as_str()?;
                    let (record, file) = artifacts.open_owned(&owner, id).ok()?;
                    if record.run_id != run
                        || item["sha256"] != record.sha256
                        || item["mime_type"] != record.content_type
                        || item["size"] != record.size_bytes
                    {
                        return None;
                    }
                    if item["transport"] == "multipart" {
                        return Some(VisualUrl::ImageFile {
                            file,
                            size: record.size_bytes.try_into().ok()?,
                            mime_type: record.content_type,
                        });
                    }
                    let url = artifacts.url(id, &record.filename, expires, false).ok()?;
                    match record.content_type.as_str() {
                        "image/jpeg" | "image/png" | "image/gif" | "image/webp" => {
                            Some(VisualUrl::Image(url))
                        }
                        "video/mp4" | "video/webm" => Some(VisualUrl::Video(url)),
                        _ => None,
                    }
                })
                .collect::<Option<Vec<_>>>()
        })
        .await
        .ok()??;
        let first = self.files.first()?.get("transport")?.as_str()?;
        let transport = if self.files.iter().all(|f| f["transport"] == first) {
            first
        } else {
            "mixed"
        };
        Some((
            VisualInput {
                message: index,
                urls,
            },
            json!({"message_index":index,"files":self.files,"transport":transport}),
        ))
    }
}

use axum::extract::{FromRequest, Multipart, Request};
use std::collections::BTreeMap;
pub(super) type Uploads = BTreeMap<usize, Binary>;
pub(super) struct Binary {
    file: File,
    size: usize,
    pub digest: String,
}
pub(super) struct TurnBody<T>(pub T, pub Uploads);

fn form_error(error: axum::extract::multipart::MultipartError) -> ApiError {
    if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
        too_large()
    } else {
        invalid("上传中断，请重新添加文件")
    }
}

// JSON retains the original contract. A multipart form carries one JSON
// metadata field and raw file_N parts indexed by the same attachment order.
impl<S: Send + Sync, T: serde::de::DeserializeOwned + Send> FromRequest<S> for TurnBody<T> {
    type Rejection = ApiError;
    async fn from_request(req: Request, state: &S) -> Result<Self, ApiError> {
        if !req
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                v.split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .eq_ignore_ascii_case("multipart/form-data")
            })
        {
            let axum::Json(input) =
                axum::Json::<T>::from_request(req, state)
                    .await
                    .map_err(|e| {
                        if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
                            too_large()
                        } else {
                            ApiError(
                                StatusCode::BAD_REQUEST,
                                "invalid_chat_input",
                                "消息格式不正确，请重新发送",
                            )
                        }
                    })?;
            return Ok(Self(input, Uploads::new()));
        }
        let mut form = Multipart::from_request(req, state)
            .await
            .map_err(|_| invalid("附件表单格式不正确"))?;
        let mut metadata = None;
        let mut uploads = Uploads::new();
        let mut total = 0;
        while let Some(mut field) = form.next_field().await.map_err(form_error)? {
            if field.name() == Some("metadata") && metadata.is_none() {
                let mut bytes = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(form_error)? {
                    if bytes.len() + chunk.len() > 5 * 1024 * 1024 {
                        return Err(too_large());
                    }
                    bytes.extend_from_slice(&chunk);
                }
                metadata =
                    Some(serde_json::from_slice(&bytes).map_err(|_| invalid("消息格式不正确"))?);
                continue;
            }
            let index = field
                .name()
                .and_then(|n| n.strip_prefix("file_"))
                .filter(|n| n.len() == 1)
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|i| *i < 8 && !uploads.contains_key(i))
                .ok_or_else(|| invalid("附件序号不正确或重复"))?;
            let mut file =
                tokio::fs::File::from_std(tempfile::tempfile().map_err(|_| unavailable())?);
            let mut hash = Sha256::new();
            let mut size = 0;
            use tokio::io::AsyncWriteExt;
            while let Some(chunk) = field.chunk().await.map_err(form_error)? {
                size += chunk.len();
                total += chunk.len();
                if size > 32 * 1024 * 1024 || total > MAX_TOTAL_BYTES {
                    return Err(too_large());
                }
                hash.update(&chunk);
                file.write_all(&chunk).await.map_err(|_| unavailable())?;
            }
            if size == 0 {
                return Err(invalid("附件不能为空"));
            }
            file.flush().await.map_err(|_| unavailable())?;
            uploads.insert(
                index,
                Binary {
                    file: file.into_std().await,
                    size,
                    digest: format!("{:x}", hash.finalize()),
                },
            );
        }
        Ok(Self(
            metadata.ok_or_else(|| invalid("缺少消息信息"))?,
            uploads,
        ))
    }
}

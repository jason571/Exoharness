// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Resolve owned file handles only at the authorized MCP wire boundary.
use crate::{Result, ToolError, ToolRuntime, validate};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;

const MAX_TOTAL: u64 = 32 * 1024 * 1024;
fn encoded_fields(schema: &Value) -> impl Iterator<Item = (&String, &Value)> {
    schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, spec)| {
            spec["type"] == "string"
                && (spec["contentEncoding"] == "base64"
                    || (spec.get("contentEncoding").is_none()
                        && (name.as_str() == "base64" || name.ends_with("_base64"))))
        })
}
// Only declared URL parameters opt into a file handoff. Never rewrite
// embedded text, free-form objects or existing HTTP(S) URLs.
fn url_fields(schema: &Value) -> impl Iterator<Item = (&String, &Value)> {
    schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, spec)| {
            (name.as_str() == "url" || name.ends_with("_url"))
                && spec.get("contentEncoding").is_none()
                && (spec["type"] == "string"
                    || spec["anyOf"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|t| t["type"] == "string")))
        })
}

pub(super) fn description(tool: &Value) -> String {
    let mut text = tool["description"].as_str().unwrap_or("").to_owned();
    let names = encoded_fields(&tool["inputSchema"])
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>();
    if !names.is_empty() {
        text.push_str(&format!(" For {}, pass the exact artifact-… ID of the saved file in this conversation. The host encodes it as Base64. Never invent or transcribe binary data.",names.join(", ")));
    }
    let urls = url_fields(&tool["inputSchema"])
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>();
    if !urls.is_empty() {
        text.push_str(&format!(" For saved files, pass the exact artifact-… ID directly in {} when no URL is supplied. The host signs it for this conversation. Never construct or guess a URL.",urls.join(", ")));
    }
    text
}
fn invalid() -> ToolError {
    ToolError::CorrectableInput("Use a saved artifact- ID from this conversation and its matching MIME type. For URL fields pass the ID directly. Base64 inputs allow up to 32 MiB in total. Do not invent URLs or Base64 or regenerate an existing result.".into())
}
impl ToolRuntime {
    pub(super) async fn mcp_arguments(
        &self,
        owner: &str,
        session: &str,
        schema: &Value,
        args: &Value,
    ) -> Result<Value> {
        let refs = encoded_fields(schema)
            .map(|field| (field, false))
            .chain(url_fields(schema).map(|field| (field, true)))
            .filter_map(|((name, spec), as_url)| {
                let id = args[name].as_str()?.strip_prefix("artifact-")?;
                Some((
                    name.clone(),
                    as_url,
                    id.to_owned(),
                    spec["contentMediaType"].as_str().map(str::to_owned),
                ))
            })
            .collect::<Vec<_>>();
        if refs.len() > 12 {
            return Err(invalid());
        }
        if refs.is_empty() {
            return Ok(args.clone());
        }
        let files = self.artifacts.clone();
        let store = self.execution.clone();
        let (owner, session, mut wire) = (owner.to_owned(), session.to_owned(), args.clone());
        let wire = tokio::task::spawn_blocking(move || {
            let mut remaining = MAX_TOTAL;
            // Share only within this dispatch. Each occurrence still counts
            // against the wire-size limit and retains its own MIME contract.
            let mut groups = std::collections::BTreeMap::new();
            for (name, as_url, digest, mime) in refs {
                groups
                    .entry(digest)
                    .or_insert_with(Vec::new)
                    .push((name, as_url, mime));
            }
            for (digest, fields) in groups {
                if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(invalid());
                }
                let (meta, file) = files
                    .open_owned(&owner, &format!("artifact-{digest}"))
                    .map_err(|_| invalid())?;
                store
                    .check_run_scope(&owner, &session, &meta.run_id)
                    .map_err(|_| invalid())?;
                let actual = meta.content_type.split(';').next().unwrap_or_default();
                for expected in fields
                    .iter()
                    .filter_map(|f| f.2.as_deref())
                    .chain(wire["mime_type"].as_str())
                {
                    if !actual
                        .eq_ignore_ascii_case(expected.split(';').next().unwrap_or_default().trim())
                    {
                        return Err(invalid());
                    }
                }
                let copies = fields.iter().filter(|f| !f.1).count();
                if meta.size_bytes <= 0 {
                    return Err(invalid());
                }
                let size = meta.size_bytes as u64;
                remaining = remaining
                    .checked_sub(size.checked_mul(copies as u64).ok_or_else(invalid)?)
                    .ok_or_else(invalid)?;
                if copies < fields.len() {
                    let expires = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_err(|_| ToolError::Storage)?
                        .as_secs()
                        + 3600;
                    let url = files
                        .url(&meta.id, &meta.filename, expires, false)
                        .map_err(|_| ToolError::Storage)?;
                    for (name, _, _) in fields.iter().filter(|f| f.1) {
                        wire[name] = Value::String(url.clone());
                    }
                }
                if copies > 0 {
                    let mut data = Vec::with_capacity(size as usize);
                    file.take(size + 1)
                        .read_to_end(&mut data)
                        .map_err(|_| ToolError::Storage)?;
                    if data.len() != size as usize
                        || format!("{:x}", Sha256::digest(&data)) != meta.sha256
                    {
                        return Err(ToolError::Storage);
                    }
                    let encoded = STANDARD.encode(data);
                    let mut names = fields.into_iter().filter(|f| !f.1);
                    if let Some((first, _, _)) = names.next() {
                        for (name, _, _) in names {
                            wire[name] = Value::String(encoded.clone());
                        }
                        wire[first] = Value::String(encoded);
                    }
                }
            }
            Ok(wire)
        })
        .await
        .map_err(|_| ToolError::Storage)??;
        validate(schema, &wire).map_err(|_| invalid())?;
        Ok(wire)
    }
}

// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only

//! Deterministic retrieval inside one already authorized immutable Skill package.
use crate::{Result, ToolError};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const INDEX: &str = "resource-index.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    version: u32,
    resources: Vec<Resource>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Resource {
    id: String,
    path: String,
    terms: Vec<String>,
    sha256: String,
}

fn invalid() -> ToolError {
    ToolError::CorrectableInput("This Skill's optional resource index is invalid; no supplementary resources were loaded. Read SKILL.md and use its primary workflow if sufficient. Do not retry the unchanged index or infer missing task permissions. No execution was submitted.".into())
}

fn matches(query: &str, term: &str) -> bool {
    query.match_indices(term).any(|(start, _)| {
        // ASCII words must not match inside unrelated words; CJK phrases match literally.
        if term.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
            !query[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_alphanumeric())
                && !query[start + term.len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
        } else {
            true
        }
    })
}

pub(crate) fn select(files: &BTreeMap<String, Vec<u8>>, query: &str) -> Result<Value> {
    rank(files, query, None, &BTreeSet::new())
}
fn rank(
    files: &BTreeMap<String, Vec<u8>>,
    query: &str,
    scores: Option<&BTreeMap<String, f64>>,
    excluded: &BTreeSet<String>,
) -> Result<Value> {
    if query.trim().is_empty() || query.chars().count() > 2000 {
        return Err(ToolError::CorrectableInput(
            "Resource query must contain 1..2000 characters".into(),
        ));
    }
    let bytes = files
        .get(INDEX)
        .filter(|b| b.len() <= 16 * 1024)
        .ok_or_else(invalid)?;
    let index: Index = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if index.version != 1 || index.resources.len() > 32 {
        return Err(invalid());
    }
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let query = query.to_lowercase();
    let mut ranked = Vec::new();
    for resource in index.resources {
        if resource.id.is_empty()
            || resource.id.len() > 100
            || !ids.insert(resource.id.clone())
            || !resource.path.starts_with("references/")
            || !resource.path.ends_with(".md")
            || resource.path.len() > 200
            || resource
                .path
                .split('/')
                .any(|p| p.is_empty() || p == "." || p == "..")
            || resource.path.contains('\\')
            || !paths.insert(resource.path.clone())
            || resource.terms.is_empty()
            || resource.terms.len() > 8
        {
            return Err(invalid());
        }
        let mut terms = BTreeSet::new();
        for term in &resource.terms {
            if !(2..=40).contains(&term.chars().count())
                || term.trim() != term
                || term.to_lowercase() != *term
                || !terms.insert(term)
                || term.chars().any(char::is_control)
            {
                return Err(invalid());
            }
        }
        let content = files
            .get(&resource.path)
            .filter(|b| b.len() <= 8192)
            .ok_or_else(invalid)?;
        if format!("{:x}", Sha256::digest(content)) != resource.sha256
            || std::str::from_utf8(content).is_err()
        {
            return Err(invalid());
        }
        if excluded.contains(&resource.id) {
            continue;
        }
        let score = resource.terms.iter().filter(|t| matches(&query, t)).count();
        let similarity = scores
            .and_then(|s| s.get(&resource.id))
            .copied()
            .unwrap_or_default();
        let semantic = (similarity.clamp(0.0, 1.0) * 1000.0) as usize;
        if score > 0 || semantic >= 720 {
            ranked.push((score * 1100 + semantic, resource));
        }
    }
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
    let mut resources = Vec::new();
    let mut total = 0;
    let mut estimate = 0;
    let mut semantic_top = None;
    for (score, resource) in ranked {
        if score < 1100 {
            // A semantic-only match must stand on its own. Reject near ties.
            if semantic_top.is_some() || !resources.is_empty() {
                continue;
            }
            semantic_top = Some(score);
            if scores.is_some_and(|s| {
                s.iter()
                    .any(|(other, v)| *other != resource.id && *v * 1000.0 + 35.0 >= score as f64)
            }) {
                continue;
            }
        }
        let content = &files[&resource.path];
        if resources.len() == 2 || total + content.len() > 8192 {
            continue;
        }
        let text = std::str::from_utf8(content).map_err(|_| invalid())?;
        let ascii = text.bytes().filter(u8::is_ascii).count();
        let cost = ascii.div_ceil(3) + text.chars().count() - ascii + 80;
        if scores.is_some() && cost + estimate > 1500 {
            continue;
        }
        estimate += cost;
        total += content.len();
        resources.push(
            json!({"id":resource.id,"path":resource.path,"sha256":resource.sha256,
            "content":std::str::from_utf8(content).map_err(|_| invalid())?}),
        );
    }
    Ok(json!({"version":1,"resources":resources,"max_resources":2,
        "message":"Selected package resources only. No match means no learned procedure applies. Current authorization, live schemas and verified receipts remain authoritative."}))
}

fn eligible(item: &Value, bindings: &Value, catalog: &BTreeMap<String, crate::Binding>) -> bool {
    item["steps"].as_array().is_none_or(|steps| {
        steps.iter().all(|step| {
            let Some(name) = step["tool"].as_str() else {
                return false;
            };
            let Some(current) = catalog.get(name) else {
                return false;
            };
            let pin = &bindings[name];
            pin.is_null()
                || (pin["revision"] == current.revision
                    && pin["capability_sha256"]
                        == format!(
                            "{:x}",
                            Sha256::digest(serde_json::to_vec(&current.capability).unwrap())
                        ))
        })
    })
}
/// Query only a previously authorized package. Never send prompts or package
/// content to a remote embedding endpoint as a side effect of Skill discovery.
pub(crate) async fn experience(
    runtime: &crate::ToolRuntime,
    id: &str,
    rev: i64,
    files: &BTreeMap<String, Vec<u8>>,
    query: &str,
    catalog: &crate::Catalog,
) -> Result<Value> {
    let index: Index =
        serde_json::from_slice(files.get(INDEX).ok_or_else(invalid)?).map_err(|_| invalid())?;
    let load = |path: &str| -> Result<Value> {
        serde_json::from_slice(files.get(path).ok_or_else(invalid)?).map_err(|_| invalid())
    };
    let data = load("evolution/experience.json")?;
    let provenance = load("evolution/provenance.json")?;
    let items = data["rules"]
        .as_array()
        .into_iter()
        .chain(data["workflows"].as_array())
        .flatten()
        .collect::<Vec<_>>();
    if items.len() != index.resources.len() {
        return Err(invalid());
    }
    let excluded = index
        .resources
        .iter()
        .zip(items)
        .filter(|(r, item)| {
            catalog
                .read
                .contains(&(id.into(), format!("experience-resource:{}", r.sha256)))
                || !eligible(item, &provenance["bindings"], &catalog.bindings)
        })
        .map(|(r, _)| r.id.clone())
        .collect::<BTreeSet<_>>();
    let fallback = rank(files, query, Some(&BTreeMap::new()), &excluded)?;
    if excluded.len() == index.resources.len() {
        return Ok(fallback);
    }
    let semantic = async {
        let encoder = runtime.model_runtime.as_ref()?.history_provider().await?;
        if encoder.is_remote() {
            return None;
        }
        let raw = files.get(INDEX)?;
        let index: Index = serde_json::from_slice(raw).ok()?;
        if !(1..=8).contains(&index.resources.len()) {
            return None;
        }
        let key = format!(
            "{:x}",
            Sha256::digest(
                serde_json::to_vec(&json!([
                    id,
                    rev,
                    encoder.revision(),
                    format!("{:x}", Sha256::digest(raw))
                ]))
                .ok()?
            )
        );
        let ids = index
            .resources
            .iter()
            .filter(|r| !excluded.contains(&r.id))
            .map(|r| r.id.clone())
            .collect::<Vec<_>>();
        let db = runtime.execution.clone();
        let (lookup, items) = (key.clone(), ids.clone());
        let missing = tokio::task::spawn_blocking(move || db.experience_missing(&lookup, &items))
            .await
            .ok()?
            .ok()??;
        let mut new = Vec::new();
        for chunk in missing.chunks(5) {
            let mut texts = Vec::new();
            for name in chunk {
                let r = index.resources.iter().find(|r| &r.id == name)?;
                let content = std::str::from_utf8(files.get(&r.path)?).ok()?;
                let condition = content
                    .lines()
                    .find_map(|s| s.strip_prefix("Applies when: "))
                    .unwrap_or("");
                texts.push(format!("{} {}", r.terms.join(" "), condition));
            }
            let vectors = encoder.encode(texts).await.ok()?;
            new.extend(chunk.iter().cloned().zip(vectors));
        }
        let vector = encoder
            .encode(vec![query.chars().take(1024).collect()])
            .await
            .ok()?
            .pop()?;
        let db = runtime.execution.clone();
        tokio::task::spawn_blocking(move || db.experience_scores(&key, &ids, &vector, &new))
            .await
            .ok()?
            .ok()
    };
    if let Ok(Some(scores)) =
        tokio::time::timeout(std::time::Duration::from_secs(2), semantic).await
    {
        rank(files, query, Some(&scores), &excluded)
    } else {
        Ok(fallback)
    }
}

#[cfg(test)]
#[path = "../tests/unit/skill_resources.rs"]
mod tests;

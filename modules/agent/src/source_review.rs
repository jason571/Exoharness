// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Review only persisted, read-only retrievals in the current turn.
use exoharness_contracts::{
    execution::{READABLE_RESULT, RESULT_READER},
    model::ToolCall,
};
use exoharness_core::context::JournalEntry;
use serde_json::Value;

pub(super) struct Page<'a> {
    pub(super) id: &'a str,
    run: &'a Value,
    tool: &'a str,
    args: &'a Value,
    pub(super) rows: &'a [Value],
    pub missing: usize,
    pub usable: usize,
}
fn error_label(s: &str) -> bool {
    let label = s.trim_start_matches(['#', ' ', '\t']).trim_end();
    if label.len() > 200 {
        return false;
    }
    let lower = label.to_ascii_lowercase();
    [
        "404 not found",
        "404 - page not found",
        "404 page not found",
        "page not found",
        "file not found",
        "403 forbidden",
        "access denied",
        "502 bad gateway",
        "503 service unavailable",
        "页面不存在",
        "访问被拒绝",
    ]
    .iter()
    .any(|prefix| {
        lower.strip_prefix(prefix).is_some_and(|suffix| {
            suffix.is_empty()
                || [" · ", " | ", " - "]
                    .iter()
                    .any(|sep| suffix.starts_with(sep))
        })
    })
}
fn body(row: &Value) -> bool {
    if row["url"].as_str().is_none_or(|s| s.trim().is_empty())
        || ["status_code", "status"].iter().any(|k| {
            let status = &row[*k];
            status
                .as_u64()
                .or_else(|| status.as_str()?.trim().parse().ok())
                .is_some_and(|n| (400..600).contains(&n))
        })
        || row["title"].as_str().is_some_and(error_label)
    {
        return false;
    }
    ["raw_content", "content", "snippet"]
        .into_iter()
        .filter_map(|key| row[key].as_str())
        .find(|s| !s.trim().is_empty())
        .is_some_and(|s| !error_label(s.trim_start().lines().next().unwrap_or_default()))
}
pub(super) fn readable(id: &str, r: &Value) -> bool {
    r["isError"] != true
        && r["is_error"] != true
        && r[READABLE_RESULT]["reader"] == RESULT_READER
        && r[READABLE_RESULT]["invocation_id"] == id
        && r[READABLE_RESULT]["run_id"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
}
pub(super) fn page(entry: &JournalEntry) -> Option<Page<'_>> {
    let JournalEntry::ToolExchange {
        invocation_id,
        tool,
        arguments: args,
        result,
        ..
    } = entry
    else {
        return None;
    };
    if !readable(invocation_id, result)
        || !(args["query"].is_string() || args["urls"].is_array() || args["url"].is_string())
    {
        return None;
    }
    let data = &result["structuredContent"];
    let failed = data["failed_results"].as_array().map_or(0, Vec::len);
    let rows = match data.get("results") {
        Some(Value::Array(rows)) => rows.as_slice(),
        None | Some(Value::Null) if failed > 0 => &[],
        _ => return None,
    };
    if rows.len() > 256
        || args["urls"].as_array().is_some_and(|v| v.len() > 256)
        || (!rows.is_empty() && failed == 0 && !rows.iter().any(|r| r.get("url").is_some()))
        || data.get("error").is_some_and(|v| !v.is_null())
    {
        return None;
    }
    let usable = rows.iter().filter(|r| body(r)).count();
    let absent = missing_urls(args, rows).count();
    let missing = (rows.len() - usable + failed).max(absent);
    Some(Page {
        id: invocation_id,
        run: &result[READABLE_RESULT]["run_id"],
        tool,
        args,
        rows,
        missing,
        usable,
    })
}

fn missing_urls<'a>(args: &'a Value, rows: &'a [Value]) -> impl Iterator<Item = usize> + 'a {
    args["urls"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(args.get("url"))
        .enumerate()
        .filter_map(|(index, url)| {
            (url.is_string() && !rows.iter().any(|row| row["url"] == *url && body(row)))
                .then_some(index)
        })
}

impl Page<'_> {
    pub(super) fn missing_indices(&self) -> Vec<usize> {
        missing_urls(self.args, self.rows).take(16).collect()
    }
    // Do not join unrelated sources to manufacture complete coverage. Combine
    // different passages of one URL, including an earlier successful retrieval.
    pub(super) fn missing_years(&self, current: &[JournalEntry]) -> Vec<u16> {
        let Some(JournalEntry::User(request)) = current.first() else {
            return vec![];
        };
        let Some(required) = crate::annual_rows::requested(request) else {
            return vec![];
        };
        let mut sources = std::collections::BTreeMap::new();
        let mut best = std::collections::BTreeSet::new();
        let mut remaining = 512 * 1024;
        for p in current
            .iter()
            .rev()
            .filter_map(page)
            .filter(|p| p.run == self.run)
        {
            for row in p.rows.iter().filter(|r| body(r)) {
                let Some(url) = row["url"].as_str() else {
                    continue;
                };
                let found = sources
                    .entry(url)
                    .or_insert_with(std::collections::BTreeSet::new);
                for text in ["raw_content", "content", "snippet"]
                    .into_iter()
                    .filter_map(|key| row[key].as_str())
                {
                    if text.len() > remaining {
                        return required.filter(|y| !best.contains(y)).collect();
                    }
                    remaining -= text.len();
                    found.extend(
                        crate::annual_rows::observations(text).filter(|y| required.contains(y)),
                    );
                    if found.len() == required.clone().count() {
                        return vec![];
                    }
                    if found.len() > best.len() {
                        best = found.clone();
                    }
                }
            }
        }
        required.filter(|y| !best.contains(y)).collect()
    }

    // Compare exact URLs across queries. This is advice only. New queries on
    // the same resource can target a different section or a different period.
    pub(super) fn reused_source(&self, entries: &[JournalEntry]) -> bool {
        if self.usable == 0 || !(self.args["urls"].is_array() || self.args["url"].is_string()) {
            return false;
        }
        entries
            .iter()
            .rev()
            .take_while(|e| !matches!(e, JournalEntry::User(_)))
            .filter_map(page)
            .any(|old| {
                old.id != self.id
                    && old.run == self.run
                    && old.tool == self.tool
                    && old.rows.iter().any(|a| {
                        body(a) && self.rows.iter().any(|b| b["url"] == a["url"] && body(b))
                    })
            })
    }
}

pub(super) fn redundant<'a>(entries: &'a [JournalEntry], call: &ToolCall) -> Option<&'a str> {
    // No fuzzy matching. A different query, cursor, date, depth or URL
    // parameter can change the evidence even on the same page.
    let args = &call.arguments;
    if !args.as_object()?.keys().all(|k| {
        matches!(
            k.as_str(),
            "query"
                | "url"
                | "urls"
                | "extract_depth"
                | "search_depth"
                | "max_results"
                | "include_raw_content"
                | "format"
                | "chunks_per_source"
                | "include_images"
                | "include_domains"
                | "exclude_domains"
                | "topic"
        )
    }) {
        return None;
    }
    for entry in entries
        .iter()
        .rev()
        .take_while(|e| !matches!(e, JournalEntry::User(_)))
    {
        let Some(p) = page(entry) else { continue };
        if p.tool != call.name
            || args
                .as_object()?
                .iter()
                .any(|(k, v)| k != "urls" && p.args.get(k) != Some(v))
            || p.args.as_object()?.keys().any(|k| args.get(k).is_none())
        {
            continue;
        }
        // A strictly smaller batch is reusable only for fully covered URLs.
        if args == p.args
            || args["urls"].as_array().is_some_and(|urls| {
                !urls.is_empty()
                    && urls.iter().all(|u| {
                        u.is_string()
                            && p.args["urls"].as_array().is_some_and(|a| a.contains(u))
                            && p.rows.iter().any(|row| row["url"] == *u && body(row))
                    })
            })
        {
            return Some(p.id);
        }
    }
    None
}

// Keep the latest source intact. A differently scoped query may return
// both new and old paragraphs. Only share byte-identical visible lines,
// matched within a URL and field. The original receipt remains untouched.
pub(super) fn share_visible(
    entries: &[JournalEntry],
    items: &mut [exoharness_core::context::ContextItem],
) {
    use exoharness_core::context::ContextItem;
    let Some(latest)=entries.iter().rev().take_while(|e| !matches!(e,JournalEntry::User(_)))
        .find(|e|matches!(e,JournalEntry::ToolExchange{invocation_id,result,..} if readable(invocation_id,result))).and_then(page) else{return;};
    // Never share a passage that might itself be projected to a pointer.
    if latest.rows.iter().any(|row|["raw_content","content"].iter().any(|k|row[*k].as_str().is_some_and(|s|s.len()>6000))) ||
        entries.iter().rev().take_while(|e|!matches!(e,JournalEntry::User(_))).any(|e| matches!(e,JournalEntry::ToolExchange{result,..} if result["_host_publication_complete"]==true)){return;}
    let Some(pos)=items.iter().position(|item|matches!(item,ContextItem::ToolExchange{invocation_id,result,..} if invocation_id==latest.id && result["structuredContent"]["results"].as_array().is_some_and(|r|r==latest.rows))) else{return;};
    let mut lines = std::collections::BTreeMap::new();
    for (index, row) in latest.rows.iter().enumerate().filter(|(_, row)| body(row)) {
        for key in ["raw_content", "content"] {
            if let Some(text) = row[key].as_str() {
                for (line, s) in text.split('\n').enumerate().filter(|(_, s)| s.len() >= 256) {
                    lines.insert((row["url"].as_str(), key, s), (index, line));
                }
            }
        }
    }
    if lines.is_empty() {
        return;
    }
    for item in items[..pos]
        .iter_mut()
        .rev()
        .take_while(|e| !matches!(e, ContextItem::User(_)))
    {
        let ContextItem::ToolExchange {
            tool,
            invocation_id,
            result,
            ..
        } = item
        else {
            continue;
        };
        if tool != latest.tool
            || !readable(invocation_id, result)
            || result[READABLE_RESULT]["run_id"] != *latest.run
        {
            continue;
        }
        // Drop only a proven JSON text mirror before changing its typed copy.
        let mut projected = crate::media_context::project(result, invocation_id);
        let Some(rows) = projected["structuredContent"]["results"].as_array_mut() else {
            continue;
        };
        let mut changed = false;
        for row in rows {
            for key in ["raw_content", "content"] {
                let Some(text) = row[key].as_str() else {
                    continue;
                };
                // An existing durable reference is cheaper for a large body.
                // Preserve exact pointer equality so the reader remains usable.
                if text.chars().count() > 2048 {
                    continue;
                }
                let mut replacement = String::new();
                for (n, s) in text.split('\n').enumerate() {
                    if n != 0 {
                        replacement.push('\n');
                    }
                    if let Some((index, line)) = lines.get(&(row["url"].as_str(), key, s)) {
                        replacement.push_str(&format!(
                            "[same text in {} results[{}].{} line {}]",
                            latest.id,
                            index,
                            key,
                            line + 1
                        ));
                    } else {
                        replacement.push_str(s);
                    }
                }
                if replacement.len() < text.len() {
                    row[key] = Value::String(replacement);
                    changed = true;
                }
            }
        }
        if changed {
            *result = projected;
        }
    }
}

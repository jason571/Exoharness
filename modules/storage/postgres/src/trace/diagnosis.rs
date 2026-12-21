// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Management-only failure evidence. Use the Run's frozen grants, never the
//! current catalog. A missing receipt or an empty search is not a denial.
use crate::Result;
use postgres::Transaction;
use serde_json::{Value, json};

pub(super) fn evidence(tx: &mut Transaction<'_>, run: &str) -> Result<Value> {
    let profile = tx.query_opt(
        "SELECT profile_snapshot_json::jsonb->>'id', profile_snapshot_json::jsonb->'revision' #>> '{}'
         FROM execution_run_agent_profiles WHERE run_id=$1", &[&run])?;
    let mut facts = json!({});
    if let Some(row) = profile {
        facts["assistant_id"] = json!(row.get::<_, Option<String>>(0));
        facts["revision"] = json!(
            row.get::<_, Option<String>>(1)
                .and_then(|s| s.parse::<u64>().ok())
        );
    }

    // Project IDs only. Avoid returning tool schemas, model settings or private prompts.
    let snapshot = tx.query_one(
        "SELECT CASE WHEN jsonb_typeof(caps)='array' THEN
            ARRAY(SELECT left(item->>'id',160) FROM jsonb_array_elements(caps) item
                  WHERE item->>'allowed'='true' AND item->>'id' IS NOT NULL LIMIT 65)
         END FROM (SELECT capability_snapshot_json::jsonb AS caps FROM execution_runs WHERE id=$1) r",
        &[&run])?;
    if let Some(mut ids) = snapshot.get::<_, Option<Vec<String>>>(0) {
        facts["truncated"] = json!(ids.len() > 64);
        ids.truncate(64);
        facts["capabilities"] = json!(ids);
    }

    // Do not parse an unbounded receipt (e.g. base64 assets) to extract a flag.
    // A large read_skill response is still identifiable by its small arguments.
    let mut seen = Vec::new();
    let mut executed = 0;
    let mut unknown = 0;
    let mut searches = 0;
    let mut empty = 0;
    for row in tx.query(
        "SELECT tool_name,outcome_status,
                CASE WHEN tool_name='read_skill' AND octet_length(arguments_json)<=4096
                     THEN left(arguments_json::jsonb->>'id',160) END,
                CASE WHEN octet_length(result_json)<=65536 THEN result_json END
         FROM execution_invocations WHERE first_run_id=$1 OR latest_run_id=$1 ORDER BY created_at,id",
        &[&run])? {
        if row.get::<_,Option<&str>>(1)!=Some("success") { continue; }
        let tool: &str = row.get(0);
        if let Some(id) = row.get::<_, Option<String>>(2)
            && id.starts_with("skill:") && !seen.contains(&id) && seen.len()<8 {
            seen.push(id);
        }
        let receipt = row.get::<_,Option<&str>>(3)
            .and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
        match receipt["_host_execution"].as_bool() {
            Some(true) => executed+=1,
            Some(false) => {},
            None => unknown+=1,
        }
        if tool == "search_capabilities" {
            searches+=1;
            if receipt["total"]==0 { empty+=1; }
        }
    }
    facts["skills_read"] = json!(seen);
    facts["successful_executions"] = json!(executed);
    facts["unknown_receipts"] = json!(unknown);
    facts["searches"] = json!(searches);
    facts["empty_searches"] = json!(empty);
    Ok(facts)
}

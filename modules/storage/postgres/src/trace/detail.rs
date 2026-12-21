// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use super::{decode_field, row_json, usage};
use crate::{PostgresStore, Result, StoreError};
use postgres::IsolationLevel;
use serde_json::{Value, json};
impl PostgresStore {
    pub fn trace_run(&self, run: &str, after: u64, limit: usize) -> Result<Value> {
        self.trace_run_page(run, after, limit, false)
    }

    /// Fetch exactly one field of a call that belongs to the specified Run.
    pub fn trace_invocation_part(&self, run: &str, id: &str, part: &str) -> Result<Value> {
        let column = match part {
            "arguments" => "arguments_json",
            "result" => "result_json",
            _ => return Err(StoreError::Invalid("invalid invocation part")),
        };
        let row = self
            .connection()?
            .query_opt(
                &format!(
                    "SELECT {column} FROM execution_invocations
                      WHERE id=$2 AND (first_run_id=$1 OR latest_run_id=$1)"
                ),
                &[&run, &id],
            )?
            .ok_or(StoreError::NotFound)?;
        let raw: Option<String> = row.get(0);
        Ok(
            json!({ "id": id, "part": part, "value": serde_json::from_str::<Value>(raw.as_deref().unwrap_or("null"))? }),
        )
    }

    pub fn trace_run_page(
        &self,
        run: &str,
        after: u64,
        limit: usize,
        compact: bool,
    ) -> Result<Value> {
        if limit == 0 || limit > 1000 || after > i64::MAX as u64 {
            return Err(StoreError::Invalid("invalid trace event page"));
        }
        let mut conn = self.connection()?;
        let mut tx = conn
            .build_transaction()
            .isolation_level(IsolationLevel::RepeatableRead)
            .read_only(true)
            .start()?;
        let row=tx.query_opt("SELECT to_jsonb(r)::text,t.prompt,t.ordinal FROM (
            SELECT id,session_id,turn_id,attempt,status,actor,error,cancel_requested,created_at,started_at,finished_at,last_sequence
            FROM execution_runs WHERE id=$1
        ) r JOIN execution_turns t ON t.id=r.turn_id",&[&run])?.ok_or(StoreError::NotFound)?;
        let prompt: String = row.get(1);
        let ordinal: i64 = row.get(2);
        let mut record = row_json(row)?;
        if let Some(b)=tx.query_opt("SELECT jsonb_build_object('limits',limits_json::jsonb,'usage',usage_json::jsonb,'stop_reason',stop_reason)::text FROM execution_run_budgets WHERE run_id=$1",&[&run])? {record["budget"]=row_json(b)?;}
        let mut calls = Vec::new();
        for row in tx.query("SELECT to_jsonb(m)::text FROM execution_model_calls m WHERE run_id=$1 ORDER BY sequence",&[&run])? {
            let mut call=row_json(row)?;
            for (source,target) in [("usage_json","usage"),("context_json","context"),("output_json","output")] {decode_field(&mut call,source,target)?;}
            call["usage_reported"]=json!(call["usage_reported"].as_i64()==Some(1));
            usage(&mut call["usage"]);calls.push(call);
        }
        let mut invocations = Vec::new();
        // Keep TOASTed file contents out of the projection, including during
        // JSON serialization. Small error receipts are useful for diagnostics.
        let query = if compact {
            "SELECT to_jsonb(i)::text FROM (
                SELECT id,capability_id,capability_revision,tool_name,arguments_digest,
                       occurrence,status,outcome_status,created_at,submitted_at,completed_at,
                       CASE WHEN outcome_status IS DISTINCT FROM 'success'
                            AND octet_length(result_json)<=16384 THEN result_json END AS result_json,
                       result_json IS NOT NULL AS has_result
                FROM execution_invocations WHERE first_run_id=$1 OR latest_run_id=$1
             ) i ORDER BY created_at,id"
        } else {
            "SELECT to_jsonb(i)::text FROM execution_invocations i
             WHERE first_run_id=$1 OR latest_run_id=$1 ORDER BY created_at,id"
        };
        for row in tx.query(query, &[&run])? {
            let mut invocation = row_json(row)?;
            if !compact {
                decode_field(&mut invocation, "arguments_json", "arguments")?;
            }
            if compact && invocation["has_result"] == true && invocation["result_json"].is_null() {
                invocation
                    .as_object_mut()
                    .ok_or(StoreError::Decode)?
                    .remove("result_json");
            } else {
                decode_field(&mut invocation, "result_json", "result")?;
            }
            // UI vocabulary differs from the durable execution-state machine.
            // The raw state remains visible and the journal is not changed.
            invocation["journal_outcome_status"] = invocation["outcome_status"].clone();
            if matches!(
                invocation["outcome_status"].as_str(),
                Some("failed_after_execution" | "rejected_before_execution")
            ) {
                invocation["outcome_status"] = json!("failed");
            }
            invocations.push(invocation);
        }
        let mut events = Vec::new();
        for row in tx.query("SELECT to_jsonb(e)::text FROM execution_events e WHERE run_id=$1 AND sequence>$2 ORDER BY sequence LIMIT $3",&[&run,&(after as i64),&(limit as i64)])? {
            let mut event=row_json(row)?;decode_field(&mut event,"payload_json","payload")?;
            let payload=event["payload"]["event"].clone();
            if payload["type"]=="chat" {event["payload"]=payload["data"]["payload"].clone();event["event_type"]=payload["data"]["payload"]["type"].clone();}
            else {event["payload"]=payload;}
            events.push(event);
        }
        // The first event page can end long before a failure. Return identifiers
        // and short reason codes only. Arguments and raw errors stay on their page.
        let mut diagnostics = Vec::new();
        let mut truncated = false;
        if matches!(record["status"].as_str(), Some("failed" | "recoverable"))
            && (after > 0 || record["last_sequence"].as_u64().unwrap_or(0) > events.len() as u64)
        {
            for row in tx.query(
                "SELECT sequence,created_at,p->>'type',left(p->>'source',80),left(p->>'tool',160),
                        left(p->>'tool_call_id',256),CASE WHEN p->>'type'='execution_exception'
                              AND p->>'reason' ~ '^[A-Za-z][A-Za-z0-9_]{0,63}$' THEN p->>'reason' END,left(p->>'receipt_state',80),
                        CASE WHEN p->>'missing_step' IN ('workflow','execution') THEN p->>'missing_step' END
                 FROM execution_events e
                 CROSS JOIN LATERAL (SELECT e.payload_json::jsonb #> '{event,data,payload}' AS p) payload
                 WHERE e.run_id=$1 AND e.event_type='pro_chat'
                   AND p->>'type' IN ('execution_exception','input_rejected','error')
                 ORDER BY sequence DESC LIMIT 13", &[&run])? {
                if diagnostics.len()==12 { truncated=true; break; }
                diagnostics.push(json!({"sequence":row.get::<_,i64>(0),"created_at":row.get::<_,i64>(1),
                    "event_type":row.get::<_,String>(2),"payload":{
                        "source":row.get::<_,Option<String>>(3),"tool":row.get::<_,Option<String>>(4),
                        "tool_call_id":row.get::<_,Option<String>>(5),"reason":row.get::<_,Option<String>>(6),
                        "receipt_state":row.get::<_,Option<String>>(7),"missing_step":row.get::<_,Option<String>>(8)}}));
            }
        }
        if matches!(record["status"].as_str(), Some("failed" | "recoverable"))
            && events.iter().chain(&diagnostics).any(|e| {
                e["event_type"] == "execution_exception"
                    && e["payload"]["source"] == "engine"
                    && e["payload"]["reason"] == "MissingExecution"
            })
        {
            record["execution_evidence"] = super::diagnosis::evidence(&mut tx, run)?;
        }
        tx.commit()?;
        Ok(
            json!({"run":record,"prompt":prompt,"turn_ordinal":ordinal,"model_calls":calls,"invocations":invocations,"events":events,"diagnostic_events":diagnostics,"diagnostics_truncated":truncated}),
        )
    }
}

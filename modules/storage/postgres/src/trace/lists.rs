// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use super::{page, row_json};
use crate::{PostgresStore, Result};
use serde_json::Value;
impl PostgresStore {
    pub fn trace_sessions(
        &self,
        session: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<Value>> {
        let (limit, offset) = page(limit, offset)?;
        // Select the page before aggregating. Each session's model ledger is
        // visited once for both the request count and total token usage.
        self.connection()?.query(
            "WITH page AS MATERIALIZED (
                SELECT s.* FROM execution_sessions s
                WHERE ($1::text IS NULL OR s.id=$1)
                  AND EXISTS(SELECT 1 FROM execution_runs r WHERE r.session_id=s.id)
                ORDER BY s.updated_at DESC,s.id DESC LIMIT $2 OFFSET $3
            )
            SELECT ((to_jsonb(s) - 'turn_total' - 'event_total') || jsonb_build_object(
                'status',latest.status,'latest_run_id',latest.id,
                'latest_prompt',COALESCE((SELECT prompt FROM execution_turns WHERE session_id=s.id ORDER BY ordinal DESC LIMIT 1),''),
                'turn_count',s.turn_total,
                'run_count',runs.total,'attention_count',runs.attention,
                'latest_attention_run_id',(SELECT id FROM execution_runs
                    WHERE session_id=s.id AND status IN ('failed','recoverable') ORDER BY created_at DESC,id DESC LIMIT 1),
                'model_call_count',calls.total,'total_tokens',calls.tokens,
                'invocation_count',(SELECT COUNT(*) FROM execution_invocations i JOIN execution_turns t ON t.id=i.turn_id WHERE t.session_id=s.id)
            ))::text FROM page s
            CROSS JOIN LATERAL (SELECT id,status FROM execution_runs WHERE session_id=s.id
                ORDER BY created_at DESC,id DESC LIMIT 1) latest
            CROSS JOIN LATERAL (SELECT count(*) total,count(*) FILTER (WHERE status IN ('failed','recoverable')) attention
                FROM execution_runs WHERE session_id=s.id) runs
            CROSS JOIN LATERAL (SELECT count(*) total,coalesce(sum((m.usage_json::jsonb->>'total_tokens')::bigint),0) tokens
                FROM execution_model_calls m JOIN execution_runs r ON r.id=m.run_id WHERE r.session_id=s.id) calls
            ORDER BY s.updated_at DESC,s.id DESC",
            &[&session,&limit,&offset])?.into_iter().map(row_json).collect()
    }
    pub fn trace_runs(&self, session: &str, limit: usize, offset: usize) -> Result<Vec<Value>> {
        let (limit, offset) = page(limit, offset)?;
        self.connection()?.query("SELECT (to_jsonb(r) || jsonb_build_object(
            'turn_ordinal',t.ordinal,'prompt_preview',left(t.prompt,300),
            'total_tokens',COALESCE((SELECT SUM((usage_json::jsonb->>'total_tokens')::bigint) FROM execution_model_calls WHERE run_id=r.id),0)
        ))::text FROM (
            SELECT id,session_id,turn_id,attempt,status,actor,error,cancel_requested,created_at,started_at,finished_at,last_sequence
            FROM execution_runs WHERE session_id=$1 ORDER BY created_at DESC,id DESC LIMIT $2 OFFSET $3
        ) r JOIN execution_turns t ON t.id=r.turn_id ORDER BY r.created_at DESC,r.id DESC",&[&session,&limit,&offset])?.into_iter().map(row_json).collect()
    }
}

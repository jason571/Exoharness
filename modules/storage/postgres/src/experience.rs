// SPDX-License-Identifier: AGPL-3.0-only
//! Terminal projections omit conversation text. Only an explicitly scoped review loads excerpts.
use crate::{PostgresStore, Result, StoreError, history_recall::encode};
use serde_json::Value;
use std::collections::BTreeMap;

impl PostgresStore {
    pub fn observations(
        &self,
        owners: &[String],
        after: i64,
        id: &str,
        limit: i64,
    ) -> Result<Vec<Value>> {
        self.assistant_observations(owners, "", after, id, limit)
    }
    pub fn assistant_observations(
        &self,
        owners: &[String],
        assistant: &str,
        after: i64,
        id: &str,
        limit: i64,
    ) -> Result<Vec<Value>> {
        self.project_observations(owners, assistant, after, id, limit, &[])
    }
    fn project_observations(
        &self,
        owners: &[String],
        assistant: &str,
        after: i64,
        id: &str,
        limit: i64,
        ids: &[String],
    ) -> Result<Vec<Value>> {
        if !(1..=100).contains(&owners.len())
            || owners.iter().any(|s| s.is_empty() || s.len() > 128)
            || after < 0
            || id.len() > 256
            || !(1..=100).contains(&limit)
        {
            return Err(StoreError::Invalid("Invalid observer scope"));
        }
        self.connection()?.query(r#"
        WITH page AS MATERIALIZED (
          SELECT r.id,r.session_id,r.turn_id,r.finished_at,r.status,r.attempt,s.owner_user_id
          FROM execution_runs r JOIN execution_sessions s ON s.id=r.session_id
          WHERE s.owner_user_id=ANY($1) AND r.finished_at IS NOT NULL
            AND (cardinality($6::text[])=0 OR r.id=ANY($6)) AND ($5::text='' OR s.archived=0) AND ($5::text='' OR EXISTS (SELECT 1 FROM execution_run_agent_profiles a WHERE a.run_id=r.id AND a.profile_snapshot_json::jsonb->>'id'=$5))
            AND (r.finished_at,r.id)>($2,$3) AND r.status IN ('succeeded','failed','recoverable','cancelled')
          ORDER BY r.finished_at,r.id LIMIT $4
        )
        SELECT (CASE WHEN $5::text='' THEN '{}'::jsonb ELSE jsonb_build_object('session_id',p.session_id) END || jsonb_build_object('id',p.id,'status',p.status,'finished_at',p.finished_at,
        'has_output', EXISTS (SELECT 1 FROM execution_turns t WHERE t.id=p.turn_id AND t.status='succeeded'
             AND length(btrim(t.answer))>0 AND NOT EXISTS (SELECT FROM execution_runs later WHERE later.turn_id=p.turn_id AND later.attempt>p.attempt))
             OR EXISTS (SELECT 1 FROM execution_run_artifacts a JOIN execution_artifact_files f ON a.id=f.artifact_id WHERE a.run_id=p.id AND f.size_bytes>0),
        'feedback',(SELECT NULLIF(action,'clear_feedback') FROM execution_response_actions WHERE run_id=p.id AND actor=p.owner_user_id AND action IN ('like','dislike','clear_feedback') ORDER BY sequence DESC LIMIT 1),
        'model_calls',COALESCE((SELECT jsonb_agg(jsonb_build_object('usage_reported',usage_reported=1,'usage',usage_json::jsonb))
                    FROM execution_model_calls WHERE run_id=p.id),'[]'),
        'steps',COALESCE((SELECT jsonb_agg(jsonb_build_object(
            'tool',i.tool_name,'repeat',i.repeated,'outcome',i.outcome_status,'state',i.status,
            'skill',CASE WHEN i.tool_name='read_skill' THEN i.arguments_json::jsonb->>'id' END,
            'revision',i.r->'revision','path',i.r->>'path','resources',jsonb_array_length(CASE WHEN jsonb_typeof(i.r->'selected_resources')='array' THEN i.r->'selected_resources' ELSE '[]' END),
            'valid',i.outcome_status='success' AND i.status='completed' AND i.r->>'id'=i.arguments_json::jsonb->>'id'
             AND length(i.r->>'content')>0 AND COALESCE(i.r->>'isError',i.r->>'is_error','false')='false',
            'denied',i.r ? '_host_authorization_denied','invalid',i.r ? '_host_input_rejection',
            'outage',i.r ? '_host_service_unavailable') ORDER BY i.created_at,i.id)
          FROM (SELECT id,tool_name,outcome_status,status,created_at,
            lag(tool_name) OVER w=tool_name AND lag(md5(arguments_json)) OVER w=md5(arguments_json) AS repeated,
            CASE WHEN tool_name='read_skill' THEN arguments_json ELSE '{}' END arguments_json,
            CASE WHEN tool_name='read_skill' OR (outcome_status IS DISTINCT FROM 'success' AND octet_length(result_json)<16384)
            THEN result_json::jsonb ELSE '{}'::jsonb END r
            FROM execution_invocations WHERE latest_run_id=p.id WINDOW w AS (ORDER BY created_at,id)
            ORDER BY created_at,id LIMIT 129) i),'[]')))::text
        FROM page p ORDER BY p.finished_at,p.id"#,&[&owners,&after,&id,&limit,&assistant,&ids])?
            .into_iter().map(|r|Ok(serde_json::from_str(r.get::<_,&str>(0))?)).collect()
    }

    /// Read current votes independently of the finished-at cursor. Only the selected page
    /// pays for invocation and model projections. No free-text columns in this list.
    pub fn review_page(
        &self,
        owners: &[String],
        assistant: &str,
        filter: &str,
        query: &str,
        marked: &[String],
        offset: i64,
    ) -> Result<Vec<Value>> {
        if assistant.is_empty()
            || !(1..=100).contains(&owners.len())
            || !(0..=100000).contains(&offset)
            || query.len() > 256
            || marked.len() > 4096
        {
            return Err(StoreError::Invalid("Invalid review scope"));
        }
        let ids:Vec<String>=self.connection()?.query(r#"
        SELECT r.id FROM execution_runs r JOIN execution_sessions s ON s.id=r.session_id
        JOIN execution_run_agent_profiles a ON a.run_id=r.id
        LEFT JOIN LATERAL (SELECT action,created_at FROM execution_response_actions
          WHERE run_id=r.id AND actor=s.owner_user_id AND action IN ('like','dislike','clear_feedback')
          ORDER BY sequence DESC LIMIT 1) f ON true
        WHERE s.archived=0 AND s.owner_user_id=ANY($1) AND a.profile_snapshot_json::jsonb->>'id'=$2
          AND r.status IN ('failed','recoverable','succeeded') AND r.finished_at IS NOT NULL
          AND ($4::text='' OR r.session_id=$4 OR r.id=$4)
          AND CASE $3::text WHEN 'all' THEN true WHEN 'marked' THEN r.id=ANY($5::text[])
            WHEN 'failed' THEN r.status<>'succeeded'
            WHEN 'recommended' THEN (r.status<>'succeeded' OR f.action IN ('like','dislike')) AND NOT r.id=ANY($5)
            ELSE f.action=$3 END
        ORDER BY greatest(r.finished_at,f.created_at) DESC,r.id DESC LIMIT 11 OFFSET $6"#,
        &[&owners,&assistant,&filter,&query,&marked,&offset])?.into_iter().map(|r|r.get(0)).collect();
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let mut rows = self.project_observations(owners, assistant, 0, "", 11, &ids)?;
        rows.sort_by_key(|row| ids.iter().position(|id| row["id"] == id.as_str()));
        Ok(rows)
    }

    /// Never attribute a replacement answer to an earlier attempt. Prior turns must
    /// have completed before this run and belong to the same assistant.
    pub fn review_context(&self, owners: &[String], assistant: &str, run: &str) -> Result<Value> {
        if assistant.is_empty() || run.is_empty() || run.len() > 256 {
            return Err(StoreError::Invalid("Invalid review target"));
        }
        let mut row = self
            .project_observations(owners, assistant, 0, "", 1, &[run.to_owned()])?
            .pop()
            .ok_or(StoreError::NotFound)?;
        let info=self.connection()?.query_opt(r#"
        SELECT jsonb_build_object('owner',s.owner_user_id,'vote',f.vote,
          'model_failed',(SELECT status='failed' FROM execution_model_calls WHERE run_id=r.id ORDER BY sequence DESC LIMIT 1),
          'exception',(SELECT jsonb_build_object('reason',left(p->>'reason',80),'notice',p->>'public_notice_code',
             'model',jsonb_typeof(p->'model_error')='object','source',p->>'source')
             FROM (SELECT payload_json::jsonb #> '{event,data,payload}' p FROM execution_events
               WHERE run_id=r.id AND event_type='pro_chat' ORDER BY sequence DESC LIMIT 8) e
             WHERE p->>'type'='execution_exception' AND p->>'severity'='error' LIMIT 1),
          'turns',(SELECT jsonb_agg(jsonb_build_object('ordinal',ordinal,'prompt',left(prompt,900),
             'answer',left(answer,1200)) ORDER BY ordinal)
            FROM (SELECT t.ordinal,t.prompt,CASE WHEN t.id<>r.turn_id OR last.id=r.id THEN t.answer END answer
              FROM execution_turns t
              JOIN LATERAL (SELECT id,finished_at,status FROM execution_runs WHERE turn_id=t.id ORDER BY attempt DESC LIMIT 1) last ON true
              JOIN execution_run_agent_profiles ap ON ap.run_id=last.id
              WHERE t.session_id=r.session_id AND t.ordinal<=target.ordinal AND (t.id=r.turn_id OR
                (last.finished_at<=r.created_at AND last.status IN ('failed','succeeded') AND ap.profile_snapshot_json::jsonb->>'id'=$2))
              ORDER BY t.ordinal DESC LIMIT 4) history),
          'comparison',(SELECT jsonb_build_object('answer',left(t.answer,900),'feedback',v.action)
             FROM (SELECT recent.id,recent.answer,recent.prompt FROM execution_sessions ss
                JOIN execution_turns recent ON ss.id=recent.session_id
                WHERE ss.owner_user_id=s.owner_user_id AND ss.archived=0 AND recent.id<>target.id AND recent.status='succeeded'
                ORDER BY recent.created_at DESC,recent.id DESC LIMIT 64) t
             JOIN LATERAL (SELECT id,status,finished_at FROM execution_runs WHERE turn_id=t.id ORDER BY attempt DESC LIMIT 1) cr ON true
             JOIN execution_run_agent_profiles cp ON cp.run_id=cr.id
             LEFT JOIN LATERAL (SELECT action FROM execution_response_actions WHERE run_id=cr.id AND actor=s.owner_user_id
               AND action IN ('like','dislike','clear_feedback') ORDER BY sequence DESC LIMIT 1) v ON true
             WHERE t.prompt=target.prompt
               AND cr.status='succeeded' AND length(btrim(t.answer))>0 AND cp.profile_snapshot_json::jsonb->>'id'=$2
               AND v.action IS DISTINCT FROM 'dislike'
             ORDER BY (v.action='like') DESC NULLS LAST,cr.finished_at DESC,cr.id DESC LIMIT 1)
        )::text
        FROM execution_runs r JOIN execution_sessions s ON s.id=r.session_id
        JOIN execution_turns target ON target.id=r.turn_id JOIN execution_run_agent_profiles a ON a.run_id=r.id
        LEFT JOIN LATERAL (SELECT jsonb_build_object('action',NULLIF(action,'clear_feedback'),'sequence',sequence,
          'reason',CASE WHEN action='dislike' THEN reason END,'detail',CASE WHEN action='dislike' THEN detail END) vote
          FROM execution_response_actions WHERE run_id=r.id AND actor=s.owner_user_id
            AND action IN ('like','dislike','clear_feedback') ORDER BY sequence DESC LIMIT 1) f ON true
        WHERE r.id=$3 AND s.owner_user_id=ANY($1) AND s.archived=0 AND a.profile_snapshot_json::jsonb->>'id'=$2
          AND r.status IN ('failed','recoverable','succeeded') AND r.finished_at IS NOT NULL"#,&[&owners,&assistant,&run])?.ok_or(StoreError::NotFound)?;
        row["review"] = serde_json::from_str(info.get(0))?;
        row["feedback"] = row["review"]["vote"]["action"].clone();
        Ok(row)
    }

    /// The exact eligible set comes from one authorized immutable package. No global neighbours.
    pub fn experience_missing(&self, key: &str, ids: &[String]) -> Result<Option<Vec<String>>> {
        let mut db = self.connection()?;
        if !db
            .query_one(
                "SELECT to_regclass(current_schema()||'.experience_embeddings') IS NOT NULL",
                &[],
            )?
            .get::<_, bool>(0)
        {
            return Ok(None);
        }
        Ok(Some(
            db.query(
                "SELECT id FROM unnest($2::text[]) id WHERE NOT EXISTS
            (SELECT FROM experience_embeddings WHERE package_key=$1 AND resource_key=id)",
                &[&key, &ids],
            )?
            .iter()
            .map(|r| r.get(0))
            .collect(),
        ))
    }
    pub fn experience_scores(
        &self,
        key: &str,
        ids: &[String],
        query: &[f32],
        new: &[(String, Vec<f32>)],
    ) -> Result<BTreeMap<String, f64>> {
        if ids.len() > 32 || new.len() > 32 || new.iter().any(|(id, _)| !ids.contains(id)) {
            return Err(StoreError::Invalid("Invalid resource set"));
        }
        let mut db = self.connection()?;
        let mut tx = db.transaction()?;
        for (id, v) in new {
            tx.execute("INSERT INTO experience_embeddings(package_key,resource_key,embedding) VALUES($1,$2,$3::text::public.vector) ON CONFLICT DO NOTHING",&[&key,id,&encode(v)?])?;
        }
        let rows=tx.query("SELECT resource_key,1-(embedding OPERATOR(public.<=>) $3::text::public.vector) FROM experience_embeddings
            WHERE package_key=$1 AND resource_key=ANY($2)",&[&key,&ids,&encode(query)?])?;
        tx.commit()?;
        Ok(rows.into_iter().map(|r| (r.get(0), r.get(1))).collect())
    }
}

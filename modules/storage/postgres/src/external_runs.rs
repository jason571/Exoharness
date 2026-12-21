// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use crate::{CreateTurn, ExecutionSnapshot, PostgresStore, Result, StoreError, codec, sessions};
use postgres::Row;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Debug, Serialize)]
pub struct ExternalRun {
    pub run_id: String,
    pub workflow: String,
    pub status: String,
    pub cursor: i64,
    pub updated_at: i64,
    pub result: Option<Value>,
    pub progress: Option<Value>,
    #[serde(skip)]
    pub owner: String,
    #[serde(skip)]
    pub input: Value,
}

pub struct ExternalRunRequest<'a> {
    pub client: &'a str,
    pub owner: &'a str,
    pub assistant: &'a str,
    pub key: &'a str,
    pub workflow: &'a str,
    pub input: &'a Value,
}

const SELECT: &str = "SELECT x.run_id,x.workflow,r.status,r.last_sequence,t.updated_at,\
    t.response_json,x.owner_user_id,x.input_json,x.request_digest,x.assistant_id,x.progress_json \
    FROM execution_external_runs x JOIN execution_runs r ON r.id=x.run_id \
    JOIN execution_turns t ON t.id=r.turn_id";

fn view(row: Row) -> Result<ExternalRun> {
    Ok(ExternalRun {
        run_id: row.get(0),
        workflow: row.get(1),
        status: row.get(2),
        cursor: row.get(3),
        updated_at: row.get(4),
        result: row
            .get::<_, Option<String>>(5)
            .as_deref()
            .map(codec::parsed)
            .transpose()?,
        progress: row
            .get::<_, Option<String>>(10)
            .as_deref()
            .map(codec::parsed)
            .transpose()?,
        owner: row.get(6),
        input: codec::parsed(&row.get::<_, String>(7))?,
    })
}

impl ExternalRunRequest<'_> {
    fn digests(&self) -> Result<(String, String)> {
        if self.key.is_empty()
            || self.key.len() > 128
            || !self.key.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(StoreError::Invalid("invalid idempotency key"));
        }
        Ok((
            format!("{:x}", Sha256::digest(self.key.as_bytes())),
            codec::digest(&serde_json::json!([self.workflow, self.input]))?,
        ))
    }

    fn validate_replay(&self, row: Row, digest: &str) -> Result<ExternalRun> {
        if row.get::<_, String>(9) != self.assistant {
            return Err(StoreError::NotFound);
        }
        if row.get::<_, String>(8) != digest {
            return Err(StoreError::Conflict);
        }
        view(row)
    }
}

impl PostgresStore {
    pub fn pending_skill_runs(&self) -> Result<Vec<(String, String)>> {
        Ok(self.connection()?.query(
            "SELECT x.run_id,x.owner_user_id FROM execution_external_runs x JOIN execution_runs r ON r.id=x.run_id \
             WHERE starts_with(x.workflow,'skill:') AND r.status IN ('queued','pending','running') ORDER BY r.created_at,r.id",
            &[],
        )?.into_iter().map(|row| (row.get(0), row.get(1))).collect())
    }
    pub fn external_run_owner(&self, run: &str) -> Result<Option<String>> {
        Ok(self
            .connection()?
            .query_opt(
                "SELECT owner_user_id FROM execution_external_runs WHERE run_id=$1",
                &[&run],
            )?
            .map(|row| row.get(0)))
    }
    pub fn external_run_receipt(
        &self,
        req: &ExternalRunRequest<'_>,
    ) -> Result<Option<ExternalRun>> {
        let (key, digest) = req.digests()?;
        self.connection()?
            .query_opt(
                &format!(
                    "{SELECT} WHERE x.client_id=$1 AND x.owner_user_id=$2 AND x.key_digest=$3"
                ),
                &[&req.client, &req.owner, &key],
            )?
            .map(|row| req.validate_replay(row, &digest))
            .transpose()
    }

    pub fn create_external_run(
        &self,
        req: &ExternalRunRequest<'_>,
        snapshot: &ExecutionSnapshot,
        title: &str,
    ) -> Result<(ExternalRun, bool)> {
        codec::identifier(req.client)?;
        codec::identifier(req.owner)?;
        codec::identifier(req.workflow)?;
        if snapshot.assistant_id != req.assistant || !req.input.is_object() {
            return Err(StoreError::Invalid("invalid execution input or assistant"));
        }
        let (key, digest) = req.digests()?;
        let mut conn = self.connection()?;
        let mut tx = conn.transaction()?;
        let lock = codec::encoded(&serde_json::json!([
            "external-run",
            req.client,
            req.owner,
            key
        ]))?;
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended($1,4271072010))",
            &[&lock],
        )?;
        if let Some(row) = tx.query_opt(
            &format!("{SELECT} WHERE x.client_id=$1 AND x.owner_user_id=$2 AND x.key_digest=$3"),
            &[&req.client, &req.owner, &key],
        )? {
            let run = req.validate_replay(row, &digest)?;
            tx.commit()?;
            return Ok((run, false));
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| StoreError::Connection)?;
        let id = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
        let (sid, turn, run) = (
            format!("task-session-{id}"),
            format!("task-turn-{id}"),
            format!("task-run-{id}"),
        );
        tx.execute(
            "INSERT INTO execution_sessions(id,title,created_at,updated_at,owner_user_id,title_source) VALUES($1,$2,$3,$3,$4,'manual')",
            &[&sid, &title, &codec::now_ms()?, &req.owner],
        )?;
        sessions::create_turn(
            &mut tx,
            CreateTurn {
                owner: req.owner,
                session_id: &sid,
                expected_session_version: 0,
                turn_id: &turn,
                run_id: &run,
                input: title,
                snapshot,
            },
        )?;
        tx.execute(
            "INSERT INTO execution_external_runs(run_id,client_id,owner_user_id,assistant_id,key_digest,request_digest,workflow,input_json) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
            &[&run, &req.client, &req.owner, &req.assistant, &key, &digest, &req.workflow, &codec::encoded(req.input)?],
        )?;
        let record = view(tx.query_one(&format!("{SELECT} WHERE x.run_id=$1"), &[&run])?)?;
        tx.commit()?;
        Ok((record, true))
    }

    pub fn external_run(
        &self,
        client: &str,
        owner: &str,
        assistant: &str,
        run: &str,
    ) -> Result<ExternalRun> {
        self.connection()?.query_opt(
            &format!("{SELECT} WHERE x.run_id=$1 AND x.client_id=$2 AND x.owner_user_id=$3 AND x.assistant_id=$4"),
            &[&run, &client, &owner, &assistant],
        )?.map(view).transpose()?.ok_or(StoreError::NotFound)
    }

    pub fn external_runs(
        &self,
        client: &str,
        owner: &str,
        assistant: &str,
        active: bool,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ExternalRun>> {
        self.connection()?.query(
            &format!("{SELECT} WHERE x.client_id=$1 AND x.owner_user_id=$2 AND x.assistant_id=$3 \
                AND (NOT $4 OR r.status IN ('queued','pending','running','waiting_authorization','recoverable')) \
                ORDER BY r.created_at DESC, r.id DESC LIMIT $5 OFFSET $6"),
            &[&client,&owner,&assistant,&active,&limit,&offset],
        )?.into_iter().map(view).collect()
    }

    pub fn pending_external_runs(&self, client: &str, prefix: &str) -> Result<Vec<ExternalRun>> {
        self.connection()?
            .query(
                &format!(
                    "{SELECT} WHERE x.client_id=$1 AND starts_with(x.workflow,$2) \
                AND r.status IN ('queued','pending','running') ORDER BY r.created_at,r.id"
                ),
                &[&client, &prefix],
            )?
            .into_iter()
            .map(view)
            .collect()
    }
}

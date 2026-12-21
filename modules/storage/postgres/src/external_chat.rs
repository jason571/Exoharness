// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

//! Durable default Session selection and atomic message/Run deduplication.
use crate::{CreateTurn, PostgresStore, Result, RunRecord, StoreError, codec, runs, sessions};
use postgres::Transaction;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub struct ExternalChatMessage {
    pub client_id: String,
    pub key: String,
    pub digest: String,
}
fn key(message: &ExternalChatMessage) -> Result<String> {
    codec::identifier(&message.client_id)?;
    if message.key.is_empty()
        || message.key.len() > 128
        || !message.key.bytes().all(|b| b.is_ascii_graphic())
        || message.digest.len() != 64
        || !message.digest.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(StoreError::Invalid(
            "invalid message idempotency key/digest",
        ));
    }
    Ok(format!("{:x}", Sha256::digest(message.key.as_bytes())))
}
fn receipt(
    tx: &mut Transaction<'_>,
    owner: &str,
    assistant: &str,
    message: &ExternalChatMessage,
    key: &str,
) -> Result<Option<RunRecord>> {
    let Some(row) = tx.query_opt(
        "SELECT q.session_id,q.run_id,q.request_digest,e.assistant_id,s.archived FROM execution_external_chat_requests q JOIN execution_external_sessions e ON e.session_id=q.session_id AND e.client_id=q.client_id AND e.owner_user_id=q.owner_user_id JOIN execution_sessions s ON s.id=e.session_id AND s.owner_user_id=e.owner_user_id WHERE q.client_id=$1 AND q.owner_user_id=$2 AND q.request_key_digest=$3",
        &[&message.client_id, &owner, &key],
    )? else { return Ok(None) };
    if row.get::<_, String>(2) != message.digest {
        return Err(StoreError::Conflict);
    }
    if row.get::<_, String>(3) != assistant || row.get::<_, i64>(4) != 0 {
        return Err(StoreError::NotFound);
    }
    Ok(Some(runs::read_run(
        tx,
        &row.get::<_, String>(0),
        &row.get::<_, String>(1),
    )?))
}
impl PostgresStore {
    pub fn external_chat_receipt(
        &self,
        owner: &str,
        assistant: &str,
        message: &ExternalChatMessage,
    ) -> Result<Option<RunRecord>> {
        let key = key(message)?;
        let mut conn = self.connection()?;
        let mut tx = conn.transaction()?;
        let result = receipt(&mut tx, owner, assistant, message, &key)?;
        tx.commit()?;
        Ok(result)
    }

    /// On first use adopt an existing authorized Session; persist that choice.
    pub fn external_chat_session(
        &self,
        owner: &str,
        client: &str,
        profile: &Value,
    ) -> Result<String> {
        codec::identifier(owner)?;
        codec::identifier(client)?;
        let assistant = profile["id"]
            .as_str()
            .ok_or(StoreError::Invalid("missing assistant"))?;
        let mut conn = self.connection()?;
        let mut tx = conn.transaction()?;
        let lock = codec::encoded(&json!(["external-chat-default", client, owner]))?;
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended($1,4271072004))",
            &[&lock],
        )?;
        if let Some(row) = tx.query_opt(
            "SELECT d.session_id,e.assistant_id,s.archived FROM execution_external_chat_defaults d JOIN execution_external_sessions e ON e.session_id=d.session_id JOIN execution_sessions s ON s.id=d.session_id AND s.owner_user_id=d.owner_user_id WHERE d.client_id=$1 AND d.owner_user_id=$2",
            &[&client, &owner],
        )? {
            if row.get::<_, String>(1) == assistant && row.get::<_, i64>(2) == 0 {
                let session = row.get(0);
                tx.commit()?;
                return Ok(session);
            }
        }
        let existing = tx.query_opt(
            "SELECT e.session_id FROM execution_external_sessions e JOIN execution_sessions s ON s.id=e.session_id AND s.owner_user_id=e.owner_user_id WHERE e.client_id=$1 AND e.owner_user_id=$2 AND e.assistant_id=$3 AND s.archived=0 ORDER BY s.updated_at DESC,s.id LIMIT 1 FOR UPDATE OF s",
            &[&client, &owner, &assistant],
        )?;
        let session: String = if let Some(row) = existing {
            row.get(0)
        } else {
            let mut random = [0u8; 16];
            getrandom::fill(&mut random).map_err(|_| StoreError::Connection)?;
            let session = format!(
                "session-{}",
                random
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            );
            let request_key = format!("{:x}", Sha256::digest(session.as_bytes()));
            let request_digest = format!(
                "{:x}",
                Sha256::digest(
                    codec::encoded(&json!({"title":null,"assistant_id":assistant}))?.as_bytes()
                )
            );
            tx.execute("INSERT INTO execution_sessions(id,title,created_at,updated_at,owner_user_id,title_source) VALUES($1,'新对话',$2,$2,$3,'placeholder')", &[&session, &codec::now_ms()?, &owner])?;
            tx.execute("INSERT INTO execution_session_agent_profiles(session_id,profile_snapshot_json) VALUES($1,$2)", &[&session, &codec::encoded(profile)?])?;
            tx.execute("INSERT INTO execution_external_sessions(session_id,client_id,owner_user_id,assistant_id,request_key_digest,request_digest) VALUES($1,$2,$3,$4,$5,$6)", &[&session, &client, &owner, &assistant, &request_key, &request_digest])?;
            session
        };
        tx.execute("INSERT INTO execution_external_chat_defaults(client_id,owner_user_id,session_id) VALUES($1,$2,$3) ON CONFLICT(client_id,owner_user_id) DO UPDATE SET session_id=EXCLUDED.session_id", &[&client, &owner, &session])?;
        tx.commit()?;
        Ok(session)
    }

    /// Exactly one caller owns launch; the receipt and Run commit together.
    pub fn create_external_chat_turn(
        &self,
        input: CreateTurn<'_>,
        message: &ExternalChatMessage,
    ) -> Result<(RunRecord, bool)> {
        let key = key(message)?;
        let mut conn = self.connection()?;
        let mut tx = conn.transaction()?;
        let lock = codec::encoded(&json!([
            "external-chat-message",
            message.client_id,
            input.owner,
            key
        ]))?;
        tx.query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended($1,4271072005))",
            &[&lock],
        )?;
        if let Some(run) = receipt(
            &mut tx,
            input.owner,
            &input.snapshot.assistant_id,
            message,
            &key,
        )? {
            tx.commit()?;
            return Ok((run, false));
        }
        if tx.query_opt("SELECT e.session_id FROM execution_external_sessions e JOIN execution_sessions s ON s.id=e.session_id AND s.owner_user_id=e.owner_user_id WHERE e.session_id=$1 AND e.client_id=$2 AND e.owner_user_id=$3 AND e.assistant_id=$4 AND s.archived=0", &[&input.session_id, &message.client_id, &input.owner, &input.snapshot.assistant_id])?.is_none() {
            return Err(StoreError::NotFound);
        }
        let owner = input.owner;
        let run = sessions::create_turn(&mut tx, input)?;
        tx.execute("INSERT INTO execution_external_chat_requests(client_id,owner_user_id,request_key_digest,request_digest,session_id,run_id) VALUES($1,$2,$3,$4,$5,$6)", &[&message.client_id, &owner, &key, &message.digest, &run.session_id, &run.id])?;
        tx.commit()?;
        Ok((run, true))
    }
}

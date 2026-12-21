// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

use crate::{AuthError, AuthStore, DEFAULT_AGENT_PROFILE_ID, helpers::now_seconds};
use exoharness_database::{OptionalExtension, Transaction, params};

pub(crate) fn migrate(store: &AuthStore) -> Result<(), AuthError> {
    let tx = store.connection()?.transaction()?;
    tx.query_row("SELECT pg_advisory_xact_lock(hashtextextended(current_schema() || ':identity-choices',4271072006)),1::BIGINT",(),|r|r.get::<_,i64>(1))?;
    if tx.execute("INSERT INTO auth_identity_migrations(version,applied_at) VALUES(2,?1) ON CONFLICT DO NOTHING",[now_seconds()])? == 1 {
        tx.execute_batch(include_str!("../migrations/0002_assistant_choices.sql"))?;
    }
    tx.commit()?;
    Ok(())
}

#[derive(Debug)]
pub struct AssistantChoices {
    pub default_id: String,
    pub additional: Vec<String>,
    pub selected: Option<String>,
}

// Serialize edits and preferences on the same account row. Never rotate the
// account revision (doing so would revoke existing login sessions).
pub(crate) fn lock_user(tx: &Transaction, user: &str) -> Result<String, AuthError> {
    tx.query_row("SELECT COALESCE(NULLIF(btrim(default_agent_profile_id),''),?2) FROM auth_users WHERE id=?1 FOR UPDATE",params![user,DEFAULT_AGENT_PROFILE_ID],|r|r.get(0)).optional()?.ok_or_else(||AuthError::Validation("用户不存在".into()))
}

pub(crate) fn replace(
    tx: &Transaction,
    user: &str,
    default_id: &str,
    ids: &[String],
) -> Result<(), AuthError> {
    let selected: Option<String> = tx
        .query_row(
            "SELECT assistant_id FROM auth_user_assistant_choices WHERE user_id=?1 AND selected=1",
            [user],
            |r| r.get(0),
        )
        .optional()?;
    tx.execute(
        "DELETE FROM auth_user_assistant_choices WHERE user_id=?1",
        [user],
    )?;
    for id in ids {
        if id == default_id {
            continue;
        }
        tx.execute("INSERT INTO auth_user_assistant_choices(user_id,assistant_id,selected) VALUES(?1,?2,?3)",params![user,id,(selected.as_ref()==Some(id)) as i64])?;
    }
    Ok(())
}

impl AuthStore {
    pub fn assistant_choices(&self, user: &str) -> Result<Option<AssistantChoices>, AuthError> {
        let conn = self.connection()?;
        let mut stmt = conn.prepare("SELECT COALESCE(NULLIF(btrim(u.default_agent_profile_id),''),?2),c.assistant_id,c.selected
            FROM auth_users u LEFT JOIN auth_user_assistant_choices c ON c.user_id=u.id
            WHERE u.id=?1 ORDER BY c.assistant_id")?;
        let rows = stmt.query_map(params![user, DEFAULT_AGENT_PROFILE_ID], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<i64>>(2)?,
            ))
        })?;
        let mut choices = None;
        for row in rows {
            let (default_id, id, selected) = row?;
            let entry = choices.get_or_insert_with(|| AssistantChoices {
                default_id,
                additional: vec![],
                selected: None,
            });
            if let Some(id) = id {
                if selected == Some(1) {
                    entry.selected = Some(id.clone());
                }
                entry.additional.push(id);
            }
        }
        Ok(choices)
    }

    pub fn choose_assistant(&self, user: &str, id: &str) -> Result<bool, AuthError> {
        let tx = self.connection()?.transaction()?;
        let default_id = lock_user(&tx, user)?;
        tx.execute(
            "UPDATE auth_user_assistant_choices SET selected=0 WHERE user_id=?1 AND selected=1",
            [user],
        )?;
        if id!=default_id && tx.execute("UPDATE auth_user_assistant_choices SET selected=1 WHERE user_id=?1 AND assistant_id=?2",params![user,id])? !=1 {
            return Ok(false); // rollback preserves the prior selection
        }
        tx.commit()?;
        Ok(true)
    }
}

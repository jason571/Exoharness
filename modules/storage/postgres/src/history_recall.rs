// SPDX-License-Identifier: AGPL-3.0-only
//! Bounded, derived history. No inference while holding a database connection.
use crate::{PostgresStore, Result, StoreError};
use postgres::Transaction;

pub struct Source {
    id: String,
    pub ordinal: i64,
    pub prompt: String,
    pub answer: String,
}
pub struct Excerpt {
    pub source: Source,
    pub text: String,
    pub terms: Vec<String>,
    pub standing: bool,
    pub vector: Option<Vec<f32>>,
}
pub struct Window {
    pub preferences: Vec<String>,
    pub vectors: bool,
    pub sources: Vec<Source>,
    session: String,
    owner: String,
    before: i64,
    revision: String,
    through: i64,
}
pub struct Hits {
    pub matches: Vec<(i64, String)>,
    pub standing: Vec<(i64, String)>,
    pub digest: Vec<(i64, String)>,
}
fn authorize(tx: &mut Transaction<'_>, owner: &str, session: &str) -> Result<bool> {
    tx.batch_execute("SET LOCAL statement_timeout='350ms'; SET LOCAL lock_timeout='100ms'")?;
    let row = tx
        .query_opt(
            "SELECT NOT EXISTS(SELECT FROM execution_external_sessions WHERE session_id=s.id)
        FROM execution_sessions s WHERE s.id=$1 AND owner_user_id=$2 AND archived=0",
            &[&session, &owner],
        )?
        .ok_or(StoreError::NotFound)?;
    Ok(row.get(0))
}
impl PostgresStore {
    pub fn history_window(
        &self,
        owner: &str,
        session: &str,
        before: i64,
        personal: bool,
        model: Option<&str>,
    ) -> Result<Window> {
        let mut conn = self.connection()?;
        let mut tx = conn.transaction()?;
        let internal = authorize(&mut tx, owner, session)?;
        let preferences = if internal && personal {
            tx.query("SELECT content FROM personal_memories WHERE owner_user_id=$1 AND enabled AND source='user'
                AND char_length(content)<=256 ORDER BY updated_at DESC,id LIMIT 4",&[&owner])?
                .into_iter().map(|r|r.get(0)).collect()
        } else {
            vec![]
        };
        let vectors=before>1 && model.is_some() && tx.query_one(
            "SELECT to_regclass(format('%I.history_embeddings',current_schema())) IS NOT NULL",&[])?.get::<_,bool>(0);
        let revision = if vectors {
            model.unwrap()
        } else {
            "lexical-v1"
        };
        let mut through = 0;
        let mut sources = Vec::new();
        if before > 1 {
            through=tx.query_opt("SELECT through_ordinal FROM history_index_progress WHERE session_id=$1 AND revision=$2",
                &[&session,&revision])?.map_or(0,|r| r.get(0));
            // Read a keyset page plus the turn just leaving the recent window.
            // LIMIT precedes status filtering so long failed sequences stay cheap.
            let rows=tx.query("WITH candidates AS (
                (SELECT id,ordinal FROM execution_turns WHERE session_id=$1 AND ordinal>$2 AND ordinal<$3 ORDER BY ordinal LIMIT 3)
                UNION SELECT id,ordinal FROM execution_turns WHERE session_id=$1 AND ordinal=$3-1 AND ordinal>$2)
                SELECT c.id,c.ordinal,t.status,left(t.prompt,513),left(coalesce(t.answer,''),513)
                FROM candidates c JOIN execution_turns t ON t.id=c.id ORDER BY c.ordinal",
                &[&session,&through,&before])?;
            for (i, r) in rows.into_iter().enumerate() {
                let ordinal = r.get(1);
                if i < 3 {
                    through = ordinal;
                }
                if r.get::<_, String>(2) == "succeeded" {
                    sources.push(Source {
                        id: r.get(0),
                        ordinal,
                        prompt: r.get(3),
                        answer: r.get(4),
                    });
                }
            }
        }
        tx.commit()?;
        Ok(Window {
            preferences,
            vectors,
            sources,
            session: session.into(),
            owner: owner.into(),
            before,
            revision: revision.into(),
            through,
        })
    }

    pub fn recall_history(
        &self,
        window: &Window,
        items: &[Excerpt],
        terms: &[String],
        query: Option<&[f32]>,
    ) -> Result<Hits> {
        let mut conn = self.connection()?;
        let mut tx = conn.transaction()?;
        let Window {
            owner,
            session,
            before,
            revision,
            through,
            ..
        } = window;
        authorize(&mut tx, owner, session)?;
        for item in items {
            let id = &item.source.id;
            let changed=tx.execute("INSERT INTO history_excerpts(turn_id,session_id,ordinal,excerpt,terms,standing)
                SELECT id,session_id,ordinal,$3,$4,$5 FROM execution_turns WHERE id=$1 AND session_id=$2 AND status='succeeded' AND ordinal<$6
                ON CONFLICT(turn_id) DO UPDATE SET excerpt=excluded.excerpt,terms=excluded.terms,standing=excluded.standing",
                &[id,session,&item.text,&item.terms,&item.standing,before])?;
            if changed == 1
                && window.vectors
                && let Some(v) = item.vector.as_deref()
            {
                tx.execute("INSERT INTO history_embeddings VALUES($1,$2,$3::text::public.vector)
                    ON CONFLICT(turn_id) DO UPDATE SET revision=excluded.revision,embedding=excluded.embedding",
                    &[id,revision,&encode(v)?])?;
            }
        }
        if !window.vectors || items.iter().all(|e| e.vector.is_some()) {
            tx.execute("INSERT INTO history_index_progress VALUES($1,$2,$3)
                ON CONFLICT(session_id) DO UPDATE SET revision=$2,through_ordinal=$3
                WHERE history_index_progress.revision<>$2 OR history_index_progress.through_ordinal<$3",
                &[session,revision,through])?;
        }
        let mut hits = Hits {
            matches: vec![],
            standing: vec![],
            digest: vec![],
        };
        let pair = |r: postgres::Row| (r.get::<_, i64>(0), r.get::<_, String>(1));
        let scope: &[&(dyn postgres::types::ToSql + Sync)] = &[session, before];
        hits.digest=tx.query("SELECT ordinal,excerpt FROM history_excerpts WHERE session_id=$1 AND ordinal<$2 ORDER BY ordinal DESC LIMIT 2",scope)?.into_iter().map(pair).collect();
        hits.standing=tx.query("SELECT ordinal,excerpt FROM history_excerpts WHERE session_id=$1 AND ordinal<$2 AND standing ORDER BY ordinal DESC LIMIT 2",scope)?.into_iter().map(pair).collect();
        if !terms.is_empty() {
            hits.matches=tx.query("WITH shortlist AS MATERIALIZED (
                SELECT ordinal,excerpt,terms FROM history_excerpts WHERE session_id=$1 AND ordinal<$2 AND terms && $3::text[] ORDER BY ordinal DESC LIMIT 64)
                SELECT ordinal,excerpt FROM shortlist ORDER BY (SELECT count(*) FROM unnest(terms) t WHERE t=ANY($3)) DESC,ordinal DESC LIMIT 2",
                &[session,before,&terms])?.into_iter().map(pair).collect();
        }
        if window.vectors
            && let Some(q) = query
        {
            // Limit before fetching TOASTed vectors. Avoid selecting neighbours
            // globally and then filtering away other users' data.
            let semantic=tx.query("WITH candidates AS MATERIALIZED (
                    (SELECT turn_id,ordinal,excerpt FROM history_excerpts WHERE session_id=$1 AND ordinal<$2 ORDER BY ordinal DESC LIMIT 1024)
                    UNION (SELECT turn_id,ordinal,excerpt FROM history_excerpts WHERE session_id=$1 AND ordinal<$2 ORDER BY ordinal LIMIT 64))
                SELECT c.ordinal,c.excerpt,v.embedding OPERATOR(public.<=>) $4::text::public.vector AS distance
                FROM candidates c CROSS JOIN LATERAL (SELECT embedding FROM history_embeddings WHERE turn_id=c.turn_id AND revision=$3 LIMIT 1) v
                ORDER BY distance,c.ordinal DESC LIMIT 2",&[session,before,revision,&encode(q)?])?;
            let mut ranked: Vec<_> = semantic
                .into_iter()
                .filter(|r| r.get::<_, f64>(2) <= 0.55)
                .map(pair)
                .collect();
            ranked.append(&mut hits.matches);
            hits.matches = ranked;
        }
        tx.commit()?;
        Ok(hits)
    }
}
pub(crate) fn encode(v: &[f32]) -> Result<String> {
    if v.len() != 1024 || v.iter().any(|x| !x.is_finite()) || !v.iter().any(|x| *x != 0.0) {
        return Err(StoreError::Invalid("invalid history vector"));
    }
    Ok(format!("{v:?}"))
}

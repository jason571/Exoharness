// SPDX-License-Identifier: AGPL-3.0-only
//! Votes remain in the conversation store. Persist only review decisions and an
//! administrator-written abstraction, scoped to an assistant and an approved job.
use super::*;
use axum::extract::Query;
use exoharness_benchmark::{Suite, digest};
use exoharness_evolution::{contracts::Policy, review};
use std::collections::BTreeMap;

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Search {
    filter: String,
    q: String,
    page: u32,
    run: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    revision: u64,
    version: u64,
    run: String,
    action: String,
    fingerprint: String,
    #[serde(default)]
    train_id: String,
    #[serde(default)]
    note: String,
}
#[derive(Default, Serialize, Deserialize)]
struct Reviews {
    version: u64,
    entries: BTreeMap<String, Value>,
    #[serde(default)]
    approvals: BTreeMap<String, BTreeMap<String, Value>>,
}
impl Reviews {
    fn visible(&self, job: &str) -> BTreeMap<String, Value> {
        let mut entries = self.entries.clone();
        if let Some(approved) = self.approvals.get(job) {
            entries.extend(approved.clone());
        }
        entries
    }
}
fn conflict() -> ApiError {
    ApiError(
        StatusCode::CONFLICT,
        "review_changed",
        "评价、上下文或审核记录已变化，请刷新后重新核对",
    )
}
fn tasks(policy: &Policy, suite: &Suite, row: &Value) -> Vec<Value> {
    if policy.s("supervision") == "self"
        || policy.value()["scope"]["user_id"]
            .as_str()
            .is_some_and(|u| row["review"]["owner"] != u)
    {
        return vec![];
    }
    suite
        .tasks()
        .iter()
        .filter(|t| t["split"] == "train" && t["group"] == policy.value()["group"])
        .map(|t| t["id"].clone())
        .collect()
}
fn checked_material(
    policy: &Policy,
    suite: &Suite,
    row: &Value,
    v: &Value,
    train: &str,
    note: &str,
) -> Result<Value> {
    if !tasks(policy, suite, row).iter().any(|id| id == train)
        || suite
            .tasks()
            .iter()
            .filter(|t| t["split"] != "train")
            .flat_map(|t| t["turns"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .any(|held| {
                note.contains(held)
                    || row["review"]["turns"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|t| t["prompt"] == held)
            })
    {
        return Err(invalid("样本与训练范围不匹配或涉及保留题目"));
    }
    review::material(v, train, note)
        .map_err(|_| invalid("请填写不含身份、链接和凭据的上下文摘要，最多 400 字"))
}
impl Admin {
    fn reviews(&self, c: &Settings) -> Result<(String, Reviews)> {
        let file = format!("reviews-{}.json", digest(&json!([c.assistant])));
        let v = self.read(&file)?;
        Ok((
            file,
            if v.is_null() {
                Reviews::default()
            } else {
                serde_json::from_value(v).map_err(unavailable)?
            },
        ))
    }
    fn sample_scope(&self) -> Result<Settings> {
        let c = self.config()?;
        if c.owners.is_empty()
            || self
                .assistants
                .detail(&c.assistant)
                .is_none_or(|a| a["enabled"] != true)
        {
            return Err(invalid("请先保存助理和分析用户范围"));
        }
        Ok(c)
    }
    fn sample_list(&self, q: Search) -> Result<Value> {
        let c = self.sample_scope()?;
        let (_, book) = self.reviews(&c)?;
        let entries = book.visible(&c.job);
        if !q.run.is_empty() {
            let row = self
                .api
                .execution
                .0
                .review_context(&c.owners, &c.assistant, &q.run)?;
            let mut v = review::preview(&row, c.high_cost).map_err(unavailable)?;
            v["revision"] = json!(c.revision);
            v["version"] = json!(book.version);
            v["entry"] = entries.get(&q.run).cloned().unwrap_or_default();
            v["job"] = json!(c.job);
            v["locked"] = json!(!c.job.is_empty() && self.started(&c.job)?);
            v["training"] = json!([]);
            if v["learnable"] == true && v["locked"] == false && !c.job.is_empty() {
                let (p, e) = self.plan(&c)?;
                let controller = e
                    .controller(&p.job, &self.root.join("state").join(&c.job))
                    .map_err(unavailable)?;
                v["training"] = json!(tasks(controller.policy, controller.suite, &row));
            }
            return Ok(v);
        }
        let filter = match q.filter.as_str() {
            "" | "recommended" => "recommended",
            "selected" | "ignored" | "approved" => "marked",
            "failed" | "like" | "dislike" | "all" => q.filter.as_str(),
            _ => return Err(invalid("未知样本筛选条件")),
        };
        let marked = entries
            .iter()
            .filter(|(_, e)| filter != "marked" || e["status"] == q.filter)
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        let rows = self.api.execution.0.review_page(
            &c.owners,
            &c.assistant,
            filter,
            q.q.trim(),
            &marked,
            i64::from(q.page.saturating_sub(1)) * 10,
        )?;
        let mut items = vec![];
        for r in rows.iter().take(10) {
            let mut v = review::summary(r, c.high_cost).map_err(unavailable)?;
            if let Some(entry) = entries.get(r["id"].as_str().unwrap_or_default()) {
                v["decision"] = entry["status"].clone();
            }
            items.push(v);
        }
        Ok(json!({"items":items,"more":rows.len()>10,"job":c.job,"revision":c.revision}))
    }
    fn decide(&self, d: Decision) -> Result<Value> {
        let _busy = self
            .busy
            .try_lock()
            .map_err(|_| invalid("任务执行中，请稍后再试"))?;
        let _lock = evidence::Exclusive::acquire(&self.root).map_err(unavailable)?;
        let c = self.sample_scope()?;
        let (file, mut book) = self.reviews(&c)?;
        if c.revision != d.revision || book.version != d.version {
            return Err(conflict());
        }
        let row = self
            .api
            .execution
            .0
            .review_context(&c.owners, &c.assistant, &d.run)?;
        let v = review::preview(&row, c.high_cost).map_err(unavailable)?;
        if v["fingerprint"] != d.fingerprint {
            return Err(conflict());
        }
        let entries = book.visible(&c.job);
        let old = entries.get(&d.run);
        if !c.job.is_empty()
            && self.started(&c.job)?
            && (d.action == "approve" || old.is_some_and(|x| x["status"] == "approved"))
        {
            return Err(invalid("任务已启动，不能更换已审核的学习材料"));
        }
        let entry = match d.action.as_str() {
            "restore" => None,
            "ignore" => Some(json!({"status":"ignored"})),
            "select" if v["learnable"] == true => {
                Some(json!({"status":"selected","fingerprint":d.fingerprint}))
            }
            "approve"
                if old.is_some_and(|e| {
                    e["status"] == "selected" && e["fingerprint"] == d.fingerprint
                }) =>
            {
                if entries
                    .values()
                    .filter(|e| e["status"] == "approved")
                    .count()
                    >= 8
                {
                    return Err(invalid("每个任务最多使用 8 条摘要"));
                }
                let (p, e) = self.plan(&c)?;
                let controller = e
                    .controller(&p.job, &self.root.join("state").join(&c.job))
                    .map_err(unavailable)?;
                let material = checked_material(
                    controller.policy,
                    controller.suite,
                    &row,
                    &v,
                    &d.train_id,
                    d.note.trim(),
                )?;
                Some(
                    json!({"status":"approved","fingerprint":d.fingerprint,"material":material,"policy":controller.policy.sha256()}),
                )
            }
            _ => return Err(invalid("请先核对可学习样本并加入待审核列表")),
        };
        if let Some(approved) = book.approvals.get_mut(&c.job) {
            approved.remove(&d.run);
        }
        book.entries.remove(&d.run);
        if let Some(e) = entry {
            if e["status"] == "approved" {
                book.approvals
                    .entry(c.job.clone())
                    .or_default()
                    .insert(d.run, e);
            } else {
                book.entries.insert(d.run, e);
            }
        }
        if book.entries.len() + book.approvals.values().map(BTreeMap::len).sum::<usize>() > 4096 {
            return Err(invalid("请先清理已有审核记录"));
        }
        book.version += 1;
        self.write(&file, &json!(book))?;
        Ok(json!({"version":book.version}))
    }

    pub(super) fn materials(
        &self,
        c: &Settings,
        policy: &Policy,
        suite: &Suite,
    ) -> Result<(Vec<Value>, u64)> {
        let (_, book) = self.reviews(c)?;
        let mut cases = vec![];
        let mut counts = BTreeMap::new();
        for (id, entry) in book.approvals.get(&c.job).into_iter().flatten() {
            if cases.len() >= 8 || entry["policy"] != policy.sha256() || c.owners.is_empty() {
                return Err(conflict());
            }
            let row = self
                .api
                .execution
                .0
                .review_context(&c.owners, &c.assistant, id)
                .map_err(|_| conflict())?;
            let v = review::preview(&row, c.high_cost).map_err(unavailable)?;
            if entry["fingerprint"] != v["fingerprint"] {
                return Err(conflict());
            }
            let m = &entry["material"];
            let train = m["train_id"].as_str().ok_or_else(conflict)?;
            let payload = checked_material(
                policy,
                suite,
                &row,
                &v,
                train,
                m["context_summary"].as_str().ok_or_else(conflict)?,
            )?;
            if payload != *m {
                return Err(conflict());
            }
            let key = digest(&json!([train, v["pattern"], v["signals"]]));
            *counts.entry(key).or_insert(0u64) += 1;
            cases.push(payload)
        }
        Ok((cases, counts.into_values().max().unwrap_or(0)))
    }
}

pub(super) async fn list(
    State(s): State<Admin>,
    Query(q): Query<Search>,
) -> Result<([(axum::http::HeaderName, &'static str); 1], Json<Value>)> {
    let v = tokio::task::spawn_blocking(move || s.sample_list(q))
        .await
        .map_err(unavailable)??;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "private, no-store")],
        Json(v),
    ))
}
pub(super) async fn update(State(s): State<Admin>, Json(d): Json<Decision>) -> Result<Json<Value>> {
    tokio::task::spawn_blocking(move || s.decide(d))
        .await
        .map_err(unavailable)?
        .map(Json)
}

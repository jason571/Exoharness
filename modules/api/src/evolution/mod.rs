// SPDX-License-Identifier: AGPL-3.0-only
//! Admin adapter. Only server-provisioned evaluation jobs are selectable.
mod jobs;
mod samples;
use crate::{ApiState, Surface, auth, errors::ApiError};
use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    middleware,
    routing::{get, post},
};
use chrono::{Local, Timelike};
use exoharness_benchmark::{evidence, harness::now_ms};
use exoharness_configuration::{Assistants, Models};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::Mutex;

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(deny_unknown_fields)]
struct Settings {
    revision: u64,
    analysis: bool,
    learning: bool,
    publish: bool,
    rollback: bool,
    assistant: String,
    owners: Vec<String>,
    job: String,
    hour: u32,
    threshold: u64,
    rounds: u64,
    budget: u64,
    high_cost: u64,
}
impl Settings {
    fn initial() -> Self {
        Self {
            hour: 3,
            threshold: 5,
            rounds: 3,
            budget: 500000,
            high_cost: 100000,
            rollback: true,
            ..Self::default()
        }
    }
    fn learning_bound(&self) -> bool {
        self.learning && !self.job.is_empty()
    }
    fn valid(&self) -> bool {
        self.hour < 24
            && (1..=1000).contains(&self.threshold)
            && (1..=20).contains(&self.rounds)
            && (1..=100000000).contains(&self.budget)
            && (1..=1000000).contains(&self.high_cost)
            && self.assistant.len() <= 128
            && self.owners.len() <= 100
            && self
                .owners
                .iter()
                .all(|s| !s.trim().is_empty() && s.len() <= 128)
            && self
                .owners
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                == self.owners.len()
            && (self.job.is_empty() || exoharness_benchmark::identifier(&self.job))
            && (!self.analysis || (!self.owners.is_empty() && !self.assistant.is_empty()))
            && (self.job.is_empty() || !self.assistant.is_empty())
            && (!self.publish || self.learning_bound())
    }
}
#[derive(Clone)]
struct Admin {
    root: PathBuf,
    api: ApiState,
    assistants: Arc<Assistants>,
    models: Arc<Models>,
    busy: Arc<Mutex<()>>,
}
fn invalid(msg: &'static str) -> ApiError {
    ApiError(
        StatusCode::UNPROCESSABLE_ENTITY,
        "evolution_configuration",
        msg,
    )
}
fn unavailable<T>(_: T) -> ApiError {
    ApiError(
        StatusCode::SERVICE_UNAVAILABLE,
        "evolution_storage",
        "无法读取进化配置或执行记录，请检查目录权限和文件格式",
    )
}
type Result<T> = std::result::Result<T, ApiError>;
impl Admin {
    fn config(&self) -> Result<Settings> {
        let path = self.root.join("console.json");
        if !path.try_exists().map_err(unavailable)? {
            return Ok(Settings::initial());
        }
        let c: Settings =
            serde_json::from_value(evidence::read_private(&path).map_err(unavailable)?)
                .map_err(unavailable)?;
        if !c.valid() {
            return Err(unavailable(()));
        }
        Ok(c)
    }
    fn read(&self, file: &str) -> Result<Value> {
        let p = self.root.join(file);
        if !p.try_exists().map_err(unavailable)? {
            return Ok(Value::Null);
        }
        evidence::read_private(&p).map_err(unavailable)
    }
    fn write(&self, file: &str, v: &Value) -> Result<()> {
        evidence::private_dir(&self.root).map_err(unavailable)?;
        evidence::write(&self.root.join(file), v).map_err(unavailable)
    }
    fn scope(c: &Settings) -> String {
        exoharness_benchmark::digest(&json!([c.assistant, c.owners, c.high_cost]))
    }
    fn signals(&self, c: &Settings) -> Result<Value> {
        let v = self.read("signals.json")?;
        Ok(if v["scope"] == Self::scope(c) {
            v
        } else {
            json!({"scope":Self::scope(c),"count":0,"groups":{},"after":0,"id":""})
        })
    }
    fn analyze(&self, c: &Settings) -> Result<Value> {
        if c.owners.is_empty() || c.assistant.is_empty() {
            return Err(invalid("请先选择助理和要分析的用户"));
        }
        let mut v = self.signals(c)?;
        let rows = self.api.execution.0.assistant_observations(
            &c.owners,
            &c.assistant,
            v["after"].as_i64().unwrap_or_default(),
            v["id"].as_str().unwrap_or_default(),
            100,
        )?;
        for row in &rows {
            let s = exoharness_evolution::observation::summarize(row, c.high_cost)
                .map_err(unavailable)?;
            v["count"] = json!(v["count"].as_u64().unwrap_or_default() + 1);
            v["after"] = row["finished_at"].clone();
            v["id"] = row["id"].clone();
            if matches!(s["class"].as_str(), Some("output_present" | "cancelled")) {
                continue;
            }
            let key = s["pattern"].as_str().ok_or_else(|| unavailable(()))?;
            let groups = v["groups"].as_object_mut().ok_or_else(|| unavailable(()))?;
            if groups.len() >= 512 && !groups.contains_key(key) {
                v["overflow"] = json!(v["overflow"].as_u64().unwrap_or_default() + 1);
                continue;
            }
            let n = groups
                .get(key)
                .and_then(|g| g["count"].as_u64())
                .unwrap_or_default()
                + 1;
            groups.insert(key.to_owned(),json!({"class":s["class"],"count":n,"tokens":s["tokens"],"session":row["session_id"],"run":row["id"],"time":row["finished_at"]}));
        }
        v["checked"] = json!(now_ms());
        v["last_page"] = json!(rows.len());
        self.write("signals.json", &v)?;
        Ok(v)
    }
    fn view(&self) -> Result<Value> {
        let c = self.config()?;
        let models = self.models.catalog();
        let default = models["default_models"]
            .get("llm")
            .unwrap_or(&models["default_model"]);
        let profiles = self
            .assistants
            .list()
            .into_iter()
            .filter(|a| a["enabled"] == true)
            .map(|a| {
                json!({
                    "id": a["id"], "name": a["display_name"],
                    "model": a["default_llm"].as_str().or_else(||default.as_str())
                })
            })
            .collect::<Vec<_>>();
        let signals = self.signals(&c)?;
        let (mut jobs, invalid_jobs) = self.jobs()?;
        jobs.sort_by_key(|j| std::cmp::Reverse(j["at"].as_u64().unwrap_or_default()));
        let learning_status = if !c.learning {
            "off"
        } else if c.job.is_empty() {
            "waiting_job"
        } else if !jobs.iter().any(|j| j["id"] == c.job && j["assistant"] == c.assistant)
            || !profiles.iter().any(|p| p["id"] == c.assistant)
        {
            "unavailable"
        } else {
            "bound"
        };
        let admission = self.read("admission.json")?;
        let reserved = if admission["date"] == Local::now().format("%F").to_string() {
            admission["jobs"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.values())
                .filter_map(Value::as_u64)
                .sum::<u64>()
        } else {
            0
        };
        Ok(
            json!({"settings":c,"learning_status":learning_status,"profiles":profiles,"jobs":jobs,"invalid_jobs":invalid_jobs,"reserved":reserved,
   "signals":signals,"busy":self.busy.try_lock().is_err(),"schedule":self.read("schedule.json")?,
   "server_time":Local::now().format("%F %H:%M %:z").to_string()}),
        )
    }
    fn validate(&self, c: &Settings) -> Result<()> {
        if !c.valid() {
            return Err(invalid("请检查时段、预算、用户范围和自动发布条件"));
        }
        if (c.analysis || c.learning && !c.assistant.is_empty())
            && self
                .assistants
                .detail(&c.assistant)
                .is_none_or(|a| a["enabled"] != true)
        {
            return Err(invalid("所选助理已停用或不存在"));
        }
        if c.learning_bound() && c.analysis && c.threshold > 8 {
            return Err(invalid("同时开启分析和学习时，同类审核样本阈值不能超过 8"));
        }
        if !c.job.is_empty() {
            let old = self.config()?;
            if c.learning || old.job != c.job || old.assistant != c.assistant {
                self.plan(c)?;
            }
        }
        Ok(())
    }
    async fn dispatch(&self, action: &str, expected: Option<&Action>) -> Result<()> {
        let _guard = self
            .busy
            .try_lock()
            .map_err(|_| invalid("有任务正在处理，请稍后再试"))?;
        let c = self.config()?;
        if expected.is_some_and(|a| a.revision != c.revision || a.job != c.job) {
            return Err(invalid("配置已变化，请刷新后重试"));
        }
        let scheduled = expected.is_none();
        // Waiting alone must not consume today's slot or create a ledger.
        // Analysis has its own authorization and can still run while waiting.
        if scheduled && !c.analysis && !c.learning_bound() {
            return Ok(());
        }
        if !scheduled && action != "analyze" && c.job.is_empty() {
            return Err(invalid("请先绑定已审核的学习任务"));
        }
        let now = Local::now();
        let day = now.format("%F").to_string();
        let mut schedule = self.read("schedule.json")?;
        if scheduled {
            if now.hour() < c.hour || schedule["date"] == day {
                return Ok(());
            }
            schedule = json!({"date":day,"status":"running","at":now_ms()});
            self.write("schedule.json", &schedule)?;
        }
        let res = async {
            if self
                .assistants
                .detail(&c.assistant)
                .is_none_or(|a| a["enabled"] != true)
            {
                return Err(invalid("所选助理已停用或不存在"));
            }
            if action == "analyze" || (scheduled && c.analysis) {
                let a = self.clone();
                let copy = c.clone();
                tokio::task::spawn_blocking(move || a.analyze(&copy))
                    .await
                    .map_err(unavailable)??;
                if !scheduled || !c.learning_bound() {
                    return Ok("analyzed");
                }
            }
            self.execute(&c, action, &day, scheduled && c.analysis)
                .await
        }
        .await;
        if scheduled {
            schedule["status"] = json!(res.as_ref().copied().unwrap_or("blocked"));
            schedule["message"] = json!(res.as_ref().err().map(|e| e.2));
            self.write("schedule.json", &schedule)?;
        }
        res.map(|_| ())
    }
}
pub fn evolution_router(
    api: ApiState,
    assistants: Arc<Assistants>,
    models: Arc<Models>,
    root: PathBuf,
) -> Router {
    if api.surface != Surface::Management {
        return Router::new();
    }
    let admin = Admin {
        root,
        api: api.clone(),
        assistants,
        models,
        busy: Arc::new(Mutex::new(())),
    };
    let worker = admin.clone();
    let mut stop = api.stop.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {_=stop.changed()=>break,_=tokio::time::sleep(Duration::from_secs(60))=>{}}
            if worker.root.join("console.json").exists() {
                let _ = worker.dispatch("run", None).await;
            }
        }
    });
    Router::new()
        .route("/v1/management/evolution", get(view).put(save))
        .route(
            "/v1/management/evolution/samples",
            get(samples::list).post(samples::update),
        )
        .route("/v1/management/evolution/actions", post(action))
        .layer(middleware::from_fn_with_state(api, auth::gate))
        .with_state(admin)
}
async fn view(State(s): State<Admin>) -> Result<Json<Value>> {
    tokio::task::spawn_blocking(move || s.view())
        .await
        .map_err(unavailable)?
        .map(Json)
}
async fn save(State(s): State<Admin>, Json(mut c): Json<Settings>) -> Result<Json<Value>> {
    tokio::task::spawn_blocking(move || {
        let _guard = s
            .busy
            .try_lock()
            .map_err(|_| invalid("任务执行中，请在本次任务结束后修改配置"))?;
        let _lock = evidence::Exclusive::acquire(&s.root).map_err(unavailable)?;
        if s.config()?.revision != c.revision {
            return Err(ApiError(
                StatusCode::CONFLICT,
                "stale_revision",
                "配置已被其他管理员修改，请刷新后重试",
            ));
        }
        c.owners.sort();
        s.validate(&c)?;
        c.revision += 1;
        s.write("console.json", &json!(c))?;
        Ok(Json(json!(c)))
    })
    .await
    .map_err(unavailable)?
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Action {
    action: String,
    revision: u64,
    job: String,
}
async fn action(
    State(s): State<Admin>,
    Json(a): Json<Action>,
) -> Result<(StatusCode, Json<Value>)> {
    if !matches!(
        a.action.as_str(),
        "analyze" | "run" | "publish" | "monitor" | "rollback"
    ) {
        return Err(invalid("未知操作"));
    }

    // Detached from the browser lifetime. A reload must never resubmit work.
    let task = tokio::spawn(async move { s.dispatch(&a.action, Some(&a)).await });
    match tokio::time::timeout(Duration::from_secs(2), task).await {
        Ok(result) => {
            result.map_err(unavailable)??;
            Ok((StatusCode::OK, Json(json!({"ok":true}))))
        }
        Err(_) => Ok((StatusCode::ACCEPTED, Json(json!({"pending":true})))),
    }
}

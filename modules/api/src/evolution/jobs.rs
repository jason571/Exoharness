// SPDX-License-Identifier: AGPL-3.0-only
//! Read the existing campaign ledger. The browser never supplies paths or credentials.
use super::*;
use exoharness_benchmark::{campaign, identifier};
use exoharness_evolution::{
    contracts::{Job, Policy},
    controller::Environment,
};
use std::path::Path;

fn job_error<T>(_: T) -> ApiError {
    invalid("任务配置、评估环境或凭据不完整，请检查服务端审核任务")
}
fn failure(e: exoharness_evolution::Error) -> ApiError {
    let msg = e.to_string();
    invalid(if msg.contains("budget") || msg.contains("admit") {
        "Token 预算不足，已停止提交"
    } else if msg.contains("revision") || msg.contains("incumbent") {
        "经验版本已变化，请核对当前版本"
    } else if msg.contains("isolation") || msg.contains("backend") || msg.contains("overlap") {
        "评估环境未隔离，已阻止执行"
    } else if msg.contains("binary") || msg.contains("executable") {
        "评估程序与线上版本不一致，请更新任务绑定"
    } else if msg.contains("evidence") || msg.contains("held") {
        "验证证据不完整或已变化"
    } else {
        "执行未确认，请检查隔离实例、权限和任务回执。系统不会自动重试"
    })
}
fn read(path: &Path) -> Result<Value> {
    if !path.try_exists().map_err(unavailable)? {
        return Ok(Value::Null);
    }
    evidence::read_private(path).map_err(unavailable)
}
pub(super) struct Plan {
    pub(super) job: Job,
    policy: Policy,
    assistant: String,
}
impl Admin {
    fn load(&self, id: &str) -> Result<Plan> {
        if !identifier(id) {
            return Err(invalid("请先选择已审核的学习任务"));
        }
        let file = self.root.join("approved").join(format!("{id}.json"));
        let job =
            Job::parse(evidence::read_private(&file).map_err(job_error)?).map_err(job_error)?;
        if job.id != id {
            return Err(job_error(()));
        }
        let policy = Policy::parse(evidence::read_private(&job.policy).map_err(job_error)?)
            .map_err(job_error)?;
        let base = evidence::read_private(&job.baseline_auth).map_err(job_error)?;
        let assistant = base["assistant_id"]
            .as_str()
            .filter(|a| !a.is_empty())
            .ok_or_else(|| job_error(()))?
            .to_owned();
        let target = evidence::read_private(&job.publication_auth).map_err(job_error)?;
        if target["management_origin"] != format!("http://127.0.0.1:{}", self.api.port)
            || evidence::read_private(&job.canary_auth).map_err(job_error)?["assistant_id"]
                != assistant
        {
            return Err(job_error(()));
        }
        Ok(Plan {
            job,
            policy,
            assistant,
        })
    }
    pub(super) fn plan(&self, c: &Settings) -> Result<(Plan, Environment)> {
        let p = self.load(&c.job)?;
        if p.assistant != c.assistant {
            return Err(invalid("审核任务与所选助理不匹配"));
        }
        if p.policy.n("max_rounds") > c.rounds || p.policy.n("max_tokens") > c.budget {
            return Err(invalid("审核任务的轮数或 Token 上限超过当前配置"));
        }
        if c.publish && p.policy.value()["publish"] != true {
            return Err(invalid("该审核任务不允许自动发布"));
        }
        if p.policy.value()["monitor_user_ids"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| !c.owners.iter().any(|u| x == u.as_str()))
        {
            return Err(invalid("审核任务的监控用户超出所选用户范围"));
        }
        let env = Environment::load(&p.job).map_err(job_error)?;
        let controller = env
            .controller(&p.job, &self.root.join("state").join(&c.job))
            .map_err(job_error)?;
        if controller.policy.sha256() != p.policy.sha256() {
            return Err(job_error(()));
        }
        Ok((p, env))
    }
    pub(super) fn started(&self, id: &str) -> Result<bool> {
        Ok(self
            .root
            .join("state")
            .join(id)
            .join("evolution.json")
            .try_exists()
            .map_err(unavailable)?)
    }
    pub(super) fn jobs(&self) -> Result<(Vec<Value>, usize)> {
        let dir = self.root.join("approved");
        if !dir.try_exists().map_err(unavailable)? {
            return Ok((vec![], 0));
        }
        evidence::private_dir(&dir).map_err(unavailable)?;
        let mut list = vec![];
        let mut errors = 0;
        for entry in dir.read_dir().map_err(unavailable)? {
            let name = entry.map_err(unavailable)?.file_name();
            let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".json")) else {
                continue;
            };
            if list.len() + errors >= 100 {
                return Err(invalid("审核任务数量超过 100，请归档历史任务"));
            }
            match self.describe(id) {
                Ok(item) => list.push(item),
                Err(_) => errors += 1,
            }
        }
        list.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
        Ok((list, errors))
    }
    fn describe(&self, id: &str) -> Result<Value> {
        let p = self.load(id)?;
        let root = self.root.join("state").join(id);
        let ledger = read(&root.join("evolution.json"))?;
        let last = ledger["rounds"]
            .as_array()
            .and_then(|a| a.last())
            .unwrap_or(&Value::Null);
        let op = read(&root.join("console-action.json"))?;
        let mut phase = ledger["phase"].as_str().unwrap_or("ready");
        if phase == "learning"
            && last["phase"]
                .as_str()
                .is_some_and(|s| s.starts_with("awaiting_"))
        {
            phase = last["phase"].as_str().unwrap()
        }
        if op["status"] == "blocked" || op["status"] == "running" {
            phase = if op["status"] == "running" && self.busy.try_lock().is_err() {
                "running"
            } else {
                "blocked"
            }
        }
        let mut reports = json!({});
        let mut rules = Value::Null;
        if let Some(round) = last["id"].as_str().filter(|s| identifier(s)) {
            for split in ["validation", "test"] {
                let report = read(&root.join(format!("{round}-{split}/evolution-report.json")))?;
                if let Some(decision) = report.get("decision") {
                    reports[split] = json!({"base":decision["base"],"candidate":decision["candidate"],"retain":decision["retain"],"reasons":decision["reasons"]});
                }
            }
            let candidate = read(&root.join(round).join("experience.json"))?;
            if !candidate.is_null() {
                rules = json!({"rules":candidate["rules"],"workflows":candidate["workflows"]})
            }
        }
        let receipt = ledger["publications"]
            .as_array()
            .and_then(|a| a.last())
            .unwrap_or(&Value::Null);
        let monitor = read(&root.join("monitor.json"))?;
        Ok(
            json!({"id":id,"assistant":p.assistant,"skill":p.policy.skill_id(),"name":p.policy.s("skill_name"),"description":p.policy.s("description"),
   "phase":phase,"rounds":ledger["rounds"].as_array().map_or(0,Vec::len),"max_rounds":p.policy.n("max_rounds"),"max_tokens":p.policy.n("max_tokens"),
   "charged":if ledger.is_null(){0}else{campaign::charges(&ledger).map_err(unavailable)?},
   "message":op["message"],"at":op["at"],"reason":last["reason"],"reports":reports,"experience":rules,
   "revision":receipt["revision"],"restore":ledger["incumbent_enabled"]==true,"monitor":monitor,"pilot":ledger["pilot_report"]["samples"],
   "auto_publish":p.policy.value()["publish"],"auto_rollback":p.policy.value()["auto_rollback"]==true}),
        )
    }
    pub(super) async fn execute(
        &self,
        c: &Settings,
        action: &str,
        day: &str,
        require_samples: bool,
    ) -> Result<&'static str> {
        let (p, env) = self.plan(c)?;
        let root = self.root.join("state").join(&c.job);
        let dir = self.root.join("state");
        let _lock = evidence::Exclusive::acquire(&dir).map_err(unavailable)?;
        let path = root.join("console-action.json");
        let previous = read(&path)?;
        if previous["status"] == "running" || previous["status"] == "blocked" {
            return Err(invalid("上次提交结果待核对，请先检查任务回执"));
        }
        let mut controller = env.controller(&p.job, &root).map_err(job_error)?;
        let ledger = read(&root.join("evolution.json"))?;
        let phase = ledger["phase"].as_str().unwrap_or("ready");
        let monitor = action == "monitor" || action == "run" && phase == "published";
        if action == "publish" && !matches!(phase, "validated" | "pilot") {
            return Err(invalid("只有通过验证的经验可发布"));
        }
        if (monitor || action == "rollback") && phase != "published" {
            return Err(invalid("当前任务尚未发布"));
        }
        if action == "run"
            && !monitor
            && (!matches!(phase, "ready" | "learning" | "pilot") || phase == "pilot" && !c.publish)
        {
            return Ok("finished");
        }
        if !monitor && action != "rollback" {
            let admin = self.clone();
            let settings = c.clone();
            let policy = controller.policy.clone();
            let suite = controller.suite.clone();
            let (cases, n) =
                tokio::task::spawn_blocking(move || admin.materials(&settings, &policy, &suite))
                    .await
                    .map_err(unavailable)??;
            if require_samples && ledger.is_null() && n < c.threshold {
                return Ok("waiting_samples");
            }
            controller.reviewed_cases = cases;
        }
        if action == "run" && !monitor && phase != "pilot" {
            let mut budget = self.read("admission.json")?;
            if budget["date"] != day {
                budget = json!({"date":day,"jobs":{}})
            }
            let reserved = budget["jobs"]
                .as_object()
                .ok_or_else(|| unavailable(()))?
                .iter()
                .filter(|(id, _)| *id != &c.job)
                .map(|(_, n)| n.as_u64().unwrap_or(u64::MAX))
                .fold(0u64, u64::saturating_add);
            if reserved.saturating_add(p.policy.n("max_tokens")) > c.budget {
                return Err(invalid("今日可用预算不足，未提交任务"));
            }
            budget["jobs"][&c.job] = json!(p.policy.n("max_tokens"));
            self.write("admission.json", &budget)?;
        }
        evidence::private_dir(&root).map_err(unavailable)?;
        let mut op = json!({"status":"running","at":now_ms(),"action":action});
        evidence::write(&path, &op).map_err(unavailable)?;
        let res = if monitor {
            controller.monitor_with_intervention(c.rollback).await
        } else if action == "rollback" {
            controller.restore_previous().await
        } else if action == "publish" {
            controller.publish().await
        } else {
            controller.run_with_publication(c.publish).await
        }
        .map_err(failure);
        op["status"] = json!(if res.is_ok() { "complete" } else { "blocked" });
        op["message"] = json!(res.as_ref().err().map(|e| e.2));
        evidence::write(&path, &op).map_err(unavailable)?;
        res.map(|_| if monitor { "monitored" } else { "complete" })
    }
}

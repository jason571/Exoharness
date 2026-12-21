// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
use crate::contracts::Policy;
use async_trait::async_trait;
use exoharness_benchmark::{
    BenchmarkHarness, ManagementPort, Result, Suite, campaign, digest, ensure, evidence, list,
    metrics::{self, Retention},
    text,
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};
pub fn reuse_failures(
    policy: &Policy,
    outcome: &Value,
    revision: &Value,
    resource_index: Option<&Value>,
) -> Result<BTreeSet<String>> {
    let mut reasons = BTreeSet::new();
    let before = outcome["first_action"].as_u64().unwrap_or(u64::MAX);
    let matches = |r: &Value| {
        r["id"] == policy.skill_id()
            && r["revision"] == *revision
            && r["position"].as_u64().is_some_and(|p| p < before)
            && r["turn"]
                .as_u64()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| outcome["run_ids"].get(n as usize))
                .is_some_and(|id| id.is_string() && id == &r["run_id"])
    };
    let roots: Vec<_> = list(&outcome["skill_reads"])?
        .iter()
        .filter(|r| matches(r) && r["path"] == "SKILL.md")
        .collect();
    if roots.is_empty() {
        reasons.insert("experience_not_read_in_every_candidate_attempt".into());
    }
    if outcome["unresolved_invocations"] == true {
        reasons.insert("unresolved_invocation".into());
    }
    if let Some(index) = resource_index {
        let valid = list(&outcome["skill_resource_reads"])?.iter().any(|r| {
            matches(r)
                && r["path"] == "resource-index.json"
                && roots.iter().any(|root| {
                    root["run_id"] == r["run_id"]
                        && root["position"].as_u64() < r["position"].as_u64()
                })
                && r["resources"].as_array().is_some_and(|v| {
                    (1..=2).contains(&v.len())
                        && v.iter().all(|s| {
                            index["resources"].as_array().is_some_and(|resources| {
                                resources.iter().any(|e| {
                                    s["path"] == e["path"]
                                        && s["sha256"] == e["sha256"]
                                        && s["id"] == e["id"]
                                })
                            })
                        })
                })
        });
        if !valid {
            reasons.insert("matching_experience_resources_not_read".into());
        }
    }
    Ok(reasons)
}
pub fn normalize(mut value: Value, skill: &str) -> Result<Value> {
    for k in ["capabilities", "capability_evidence"] {
        let values = list(&value[k])?
            .iter()
            .filter(|r| r["id"] != skill)
            .cloned()
            .collect::<Vec<_>>();
        value[k] = json!(values);
    }
    Ok(value)
}
pub async fn stable(port: &dyn BenchmarkHarness, skill: &str) -> Result<Value> {
    let mut config = port.configuration().await?;
    let id = text(&config["profile"]["id"])?;
    config["profile"] = port
        .management()
        .api(
            &format!("/v1/agent-profiles/{}", exoharness_benchmark::encoded(id)),
            None,
            "GET",
            false,
        )
        .await?;
    normalize(config, skill)
}
pub async fn check_isolation(
    baseline: &dyn BenchmarkHarness,
    canary: &dyn BenchmarkHarness,
    production: &dyn ManagementPort,
) -> Result<String> {
    let left = [baseline.portal(), baseline.management().origin()];
    let right = [canary.portal(), canary.management().origin()];
    ensure(
        !left.contains(&production.origin())
            && !right.contains(&production.origin())
            && left.iter().all(|url| !right.contains(url)),
        "Evaluation and production addresses overlap",
    )?;
    let mut unique = BTreeSet::new();
    let mut installs = Vec::new();
    for port in [production, baseline.management(), canary.management()] {
        let id = port
            .api("/v1/evaluation/identity", None, "GET", false)
            .await?;
        ensure(
            id["protocol"] == 1 && id.get("embedding").is_some(),
            "Unknown evaluation protocol",
        )?;
        for field in ["instance", "execution", "registry", "packages"] {
            let value = text(&id[field])?;
            ensure(
                !value.trim().is_empty() && unique.insert(value.to_owned()),
                "Missing or shared evaluation backend",
            )?;
        }
        installs.push(id);
    }
    for (port, i) in [(baseline, 1), (canary, 2)] {
        ensure(
            port.portal_identity().await? == installs[i],
            "Portal and management do not share an instance",
        )?;
        ensure(
            installs[0]["embedding"] == installs[i]["embedding"],
            "Embedding configuration differs",
        )?;
    }
    // Process IDs may change on restart. Pin durable storage, not the process lifetime.
    for id in &mut installs {
        id.as_object_mut().unwrap().remove("instance");
    }
    Ok(digest(&json!(installs)))
}
pub async fn check_environment(
    policy: &Policy,
    baseline: &dyn BenchmarkHarness,
    canary: &dyn BenchmarkHarness,
    production: &dyn ManagementPort,
) -> Result<String> {
    if policy.value()["scope"]["kind"] == "user" {
        ensure(
            [baseline, canary]
                .iter()
                .all(|p| policy.value()["scope"]["user_id"] == p.user_id()),
            "User-scoped evaluation principal mismatch",
        )?;
    }
    let pinned = policy.s("baseline_binary_sha256");
    ensure(
        production.runtime()? == pinned
            && baseline.management().runtime()? == pinned
            && canary.management().runtime()? == pinned,
        "Use the pinned actual production binary",
    )?;
    let isolation = check_isolation(baseline, canary, production).await?;
    let skill = policy.skill_id();
    let a = stable(baseline, &skill).await?;
    let b = stable(canary, &skill).await?;
    let actual = normalize(
        production.configuration(text(&a["profile"]["id"])?).await?,
        &skill,
    )?;
    ensure(
        digest(&a) == digest(&b) && digest(&a) == digest(&actual),
        "Model, assistant, permissions or unrelated capabilities differ",
    )?;
    let access = &b["profile"]["access"]["skills"];
    ensure(
        access["mode"] == "all"
            || access["ids"]
                .as_array()
                .is_some_and(|ids| ids.contains(&json!(skill))),
        "Canary assistant lacks experience Skill authorization",
    )?;
    baseline.fingerprint().await?;
    canary.fingerprint().await?;
    Ok(digest(&json!([actual, isolation])))
}
struct Scoped<'a> {
    port: &'a dyn BenchmarkHarness,
    skill: String,
}
#[async_trait]
impl BenchmarkHarness for Scoped<'_> {
    fn run_ceiling(&self) -> u64 {
        self.port.run_ceiling()
    }
    fn user_id(&self) -> &str {
        self.port.user_id()
    }
    fn portal(&self) -> &str {
        self.port.portal()
    }
    fn management(&self) -> &dyn ManagementPort {
        self.port.management()
    }
    async fn configuration(&self) -> Result<Value> {
        self.port.configuration().await
    }
    async fn configuration_fingerprint(&self) -> Result<String> {
        Ok(digest(&stable(self.port, &self.skill).await?))
    }
    async fn fingerprint(&self) -> Result<String> {
        self.port.fingerprint().await
    }
    async fn portal_identity(&self) -> Result<Value> {
        self.port.portal_identity().await
    }
    async fn execute_as(
        &self,
        root: &Path,
        prompts: &[String],
        fingerprint: &str,
        attachments: &[Value],
        purpose: exoharness_benchmark::harness::Purpose,
    ) -> Result<Value> {
        self.port
            .execute_as(root, prompts, fingerprint, attachments, purpose)
            .await
    }
}
pub fn phase_suite(suite: &Suite, group: &str, split: &str) -> Result<Suite> {
    let regression_groups: BTreeSet<_> = suite
        .tasks()
        .iter()
        .filter(|t| split == "test" && t["split"] == "regression")
        .map(|t| t["group"].as_str().unwrap())
        .collect();
    let mut tasks: Vec<_> = suite
        .tasks()
        .iter()
        .filter(|t| {
            (t["group"] == group && (t["split"] == "train" || t["split"] == split))
                || (regression_groups.contains(t["group"].as_str().unwrap())
                    && matches!(t["split"].as_str(), Some("train" | "regression")))
        })
        .cloned()
        .collect();
    ensure(
        tasks.iter().any(|t| t["split"] == split),
        "Evolution needs separate validation and test tasks",
    )?;
    for task in &mut tasks {
        if task["split"] == split {
            task["split"] = json!("test");
        }
    }
    let id = suite.value()["id"].as_str().expect("suite id");
    let mut value = json!({"version":1,"id":format!("{}_{}",id.chars().take(55).collect::<String>(),split),"tasks":tasks});
    if let Some(rules) = suite.value().get("rules") {
        value["rules"] = rules.clone();
    }
    Suite::parse(value)
}
pub struct Phase<'a> {
    pub split: &'a str,
    pub learning_tokens: u64,
    pub max_tokens: u64,
    pub revision: &'a Value,
    pub resource_index: Option<&'a Value>,
}
pub async fn compare(
    policy: &Policy,
    suite: &Suite,
    baseline: &dyn BenchmarkHarness,
    canary: &dyn BenchmarkHarness,
    root: &Path,
    input_root: Option<&Path>,
    phase: Phase<'_>,
) -> Result<Value> {
    let current = phase_suite(suite, policy.s("group"), phase.split)?;
    let a = Scoped {
        port: baseline,
        skill: policy.skill_id(),
    };
    let b = Scoped {
        port: canary,
        skill: policy.skill_id(),
    };
    let options = campaign::Options {
        repeats: policy.n("repeats"),
        max_tokens: phase.max_tokens,
        run_reservation: policy.n("run_reservation"),
        input_root: input_root.map(ToOwned::to_owned),
    };
    let original = campaign::run(&current, &a, Some(&b), root, &options, false).await?;
    let mut report = original.clone();
    report["learning_tokens"] = json!(phase.learning_tokens);
    let rows = list(&report["rows"])?;
    let ids = list(&report["expected_tasks"])?
        .iter()
        .map(|v| Ok(text(v)?.to_string()))
        .collect::<Result<Vec<_>>>()?;
    let tolerance = policy.value()["cost_tolerance"].as_f64().unwrap_or(0.40);
    let mut decision = metrics::retain_with_tolerance(
        rows,
        Retention {
            tasks: &ids,
            repeats: policy.n("repeats"),
            learning_tokens: Some(phase.learning_tokens),
            min_savings: policy.value()["min_savings"].as_f64().expect("fraction"),
            runtimes: Some(&report["runtime_fingerprints"]),
        },
        tolerance,
    );
    let mut reasons: std::collections::BTreeSet<String> = list(&decision["reasons"])?
        .iter()
        .map(|v| text(v).map(ToOwned::to_owned))
        .collect::<Result<_>>()?;
    let candidates: Vec<_> = rows.iter().filter(|r| r["mode"] == "candidate").collect();
    if candidates.is_empty() || candidates.iter().any(|r| r["delivered"] != true) {
        reasons.insert("candidate_delivery_failed".into());
    }
    if decision["candidate_tokens_per_delivery_including_learning"]
        .as_f64()
        .is_none_or(|v| v > policy.n("max_tokens_per_delivery") as f64)
    {
        reasons.insert("delivery_token_ceiling".into());
    }
    for row in candidates {
        if row["tokens"]
            .as_u64()
            .is_none_or(|v| v > policy.n("max_tokens_per_delivery"))
        {
            reasons.insert("attempt_token_ceiling".into());
        }
        let outcome = evidence::read(&root.join(text(&row["key"])?).join("outcome.json"))?;
        if row["split"] == "regression" {
            if list(&outcome["skill_reads"])?
                .iter()
                .any(|r| r["id"] == policy.skill_id())
            {
                reasons.insert("unrelated_experience_read".into());
            }
            continue;
        }
        reasons.extend(reuse_failures(
            policy,
            &outcome,
            phase.revision,
            phase.resource_index,
        )?);
    }
    if list(&original["decision"]["reasons"])?
        .iter()
        .any(|r| r == "model_binding_drift" || r == "runtime_drift")
    {
        reasons.insert("model_or_runtime_drift".into());
    }
    decision["retain"] = json!(reasons.is_empty());
    decision["reasons"] = json!(reasons);
    report["decision"] = decision;
    report["original_suite_sha256"] = json!(suite.sha256());
    report["evaluation_split"] = json!(phase.split);
    report["policy_sha256"] = json!(policy.sha256());
    report["actual_persisted_skill"] = json!(true);
    report["skill_revision"] = phase.revision.clone();
    // Bind human review to exactly the report the reviewer saw. Recompute the
    // target-only gain when a review changes delivery outcomes.
    let target_gate = |report: &mut Value| -> Result<()> {
        let targets: Vec<_> = list(&report["rows"])?
            .iter()
            .filter(|r| r["split"] != "regression")
            .cloned()
            .collect();
        if targets.len() != list(&report["rows"])?.len() {
            let target_ids: Vec<_> = ids
                .iter()
                .filter(|id| targets.iter().any(|r| r["task_id"] == **id))
                .cloned()
                .collect();
            let target = metrics::retain_with_tolerance(
                &targets,
                Retention {
                    tasks: &target_ids,
                    repeats: policy.n("repeats"),
                    learning_tokens: Some(phase.learning_tokens),
                    min_savings: policy.value()["min_savings"].as_f64().unwrap(),
                    runtimes: Some(&report["runtime_fingerprints"]),
                },
                tolerance,
            );
            if target["retain"] != true {
                report["decision"]["retain"] = json!(false);
                report["decision"]["reasons"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!("target_group_not_improved"));
            }
            report["decision"]["target_only"] = target;
        }
        Ok(())
    };
    target_gate(&mut report)?;
    let reviewfile = root.join("delivery-review.json");
    if reviewfile.exists() {
        let hard_reasons: std::collections::BTreeSet<String> =
            list(&report["decision"]["reasons"])?
                .iter()
                .filter(|r| {
                    *r != "target_group_not_improved"
                        && *r != "delivery_review_pending"
                        && *r != "no_measured_gain_including_learning"
                })
                .map(|r| text(r).map(ToOwned::to_owned))
                .collect::<Result<_>>()?;
        report = campaign::review(&report, &evidence::read_private(&reviewfile)?)?;
        let mut reviewed = metrics::retain_with_tolerance(
            list(&report["rows"])?,
            Retention {
                tasks: &ids,
                repeats: policy.n("repeats"),
                learning_tokens: Some(phase.learning_tokens),
                min_savings: policy.value()["min_savings"].as_f64().expect("fraction"),
                runtimes: Some(&report["runtime_fingerprints"]),
            },
            tolerance,
        );
        let mut reasons: std::collections::BTreeSet<String> = list(&reviewed["reasons"])?
            .iter()
            .map(|r| text(r).map(ToOwned::to_owned))
            .collect::<Result<_>>()?;
        reasons.extend(hard_reasons);
        if list(&report["rows"])?
            .iter()
            .any(|r| r["mode"] == "candidate" && r["delivered"] != true)
        {
            reasons.insert("candidate_delivery_failed".into());
        }
        if reviewed["candidate_tokens_per_delivery_including_learning"]
            .as_f64()
            .is_none_or(|v| v > policy.n("max_tokens_per_delivery") as f64)
        {
            reasons.insert("delivery_token_ceiling".into());
        }
        reviewed["retain"] = json!(reasons.is_empty());
        reviewed["reasons"] = json!(reasons);
        report["decision"] = reviewed;
        target_gate(&mut report)?;
    }
    evidence::write(&root.join("evolution-report.json"), &report)?;
    Ok(report)
}

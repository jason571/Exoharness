// SPDX-License-Identifier: AGPL-3.0-only
use crate::{ledger::Ledger, observation, package, publisher::Publisher};
use exoharness_benchmark::{Result, ensure, evidence, list, text};
use serde_json::{Value, json};

fn matched(row: &Value, skill: &str, revision: &Value, index: bool) -> Result<bool> {
    let mut root = false;
    for step in list(&row["steps"])? {
        if !matches!(
            step["tool"].as_str(),
            Some("read_skill" | "activate_tools" | "search_capabilities")
        ) {
            break;
        }
        if step["tool"] != "read_skill"
            || step["skill"] != skill
            || step["revision"] != *revision
            || step["valid"] != true
        {
            continue;
        }
        if step["path"] == "SKILL.md" {
            root = true;
            if !index {
                return Ok(true);
            }
        }
        if root
            && step["path"] == "resource-index.json"
            && matches!(step["resources"].as_u64(), Some(1..=2))
        {
            return Ok(true);
        }
    }
    Ok(false)
}
pub(crate) async fn window(
    p: &Publisher<'_>,
    ledger: &mut Ledger,
    publication: &Value,
    pilot: bool,
) -> Result<Value> {
    let policy = p.policy;
    let owners = list(
        &policy.value()[if pilot {
            "pilot_user_ids"
        } else {
            "monitor_user_ids"
        }],
    )?;
    let rev = &publication["revision"];
    let key = format!("{}-{}", if pilot { "pilot" } else { "published" }, rev);
    let mut data = ledger.state["windows"].get(&key).cloned().unwrap_or_else(
        || json!({"cursor":{"after":publication["observed_after"],"id":""},"samples":[]}),
    );
    let page = observation::page(p.client, owners, &mut data["cursor"]).await?;
    let samples = data["samples"].as_array_mut().expect("observation window");
    for row in &page {
        if row["status"] != "cancelled"
            && matched(
                row,
                &policy.skill_id(),
                rev,
                publication["requires_resources"] == true,
            )?
        {
            let sample = observation::summarize(row, policy.n("monitor_max_tokens"))?;
            if !matches!(
                sample["class"].as_str(),
                Some("outage" | "permission" | "unresolved")
            ) {
                samples.push(sample);
            }
        }
    }
    samples.drain(..samples.len().saturating_sub(1000));
    let n = samples.len();
    let failures = samples.iter().filter(|s| s["succeeded"] != true).count();
    let tokens: Option<u64> = samples
        .iter()
        .try_fold(0u64, |acc, s| acc.checked_add(s["tokens"].as_u64()?));
    let mean = tokens.filter(|_| n > 0).map(|t| t as f64 / n as f64);
    let full = n as u64
        >= policy.n(if pilot {
            "pilot_samples"
        } else {
            "monitor_min_samples"
        });
    let regression = full
        && (failures as f64 / n as f64 > policy.value()["monitor_failure_rate"].as_f64().unwrap()
            || mean.is_none_or(|t| t > policy.n("monitor_max_tokens") as f64));
    let result = json!({"status":if regression{"regression"}else if pilot && full && page.len()<100{"passed"}else{"observing"},
 "samples":n,"failures":failures,"mean_tokens":mean,"skill_revision":rev,"suspended":false,"sampling":"incremental","processed":page.len()});
    ledger.state["windows"][&key] = data;
    ledger.save()?;
    Ok(result)
}
pub async fn observe(p: &Publisher<'_>, ledger: &mut Ledger) -> Result<Value> {
    observe_with_intervention(p, ledger, true).await
}
pub(crate) async fn observe_with_intervention(
    p: &Publisher<'_>,
    ledger: &mut Ledger,
    allow: bool,
) -> Result<Value> {
    let Some(publication) = list(&ledger.state["publications"])?
        .last()
        .cloned()
        .filter(|_| {
            p.policy.value()["monitor_user_ids"]
                .as_array()
                .is_some_and(|v| !v.is_empty())
        })
    else {
        return Ok(json!({"status":"not_configured","samples":0}));
    };
    let rev = &publication["revision"];
    let key = rev.to_string();
    if let Some(record) = ledger.state["interventions"]
        .get(&key)
        .filter(|r| r["phase"] == "confirmed")
    {
        return Ok(record["report"].clone());
    }
    let result = if let Some(saved) = ledger.state["interventions"].get(&key) {
        saved["report"].clone()
    } else {
        window(p, ledger, &publication, false).await?
    };
    if allow && result["status"] == "regression" && p.policy.value()["auto_suspend"] == true {
        return intervene(p, ledger, &publication, result, false).await;
    }
    evidence::write(&ledger.root.join("monitor.json"), &result)?;
    Ok(result)
}
pub(crate) async fn restore_previous(p: &Publisher<'_>, ledger: &mut Ledger) -> Result<Value> {
    let receipt = list(&ledger.state["publications"])?
        .last()
        .cloned()
        .unwrap_or(Value::Null);
    ensure(
        ledger.state["phase"] == "published"
            && receipt["revision"].is_number()
            && ledger.state["incumbent_enabled"] == true,
        "Missing verified previous release",
    )?;
    ensure(
        ledger.state["interventions"]
            .get(receipt["revision"].to_string())
            .is_none(),
        "Intervention already submitted",
    )?;
    intervene(
        p,
        ledger,
        &receipt,
        json!({"status":"manual_restore"}),
        true,
    )
    .await
}
async fn intervene(
    p: &Publisher<'_>,
    ledger: &mut Ledger,
    publication: &Value,
    mut result: Value,
    manual: bool,
) -> Result<Value> {
    let rev = &publication["revision"];
    let key = rev.to_string();
    {
        if ledger.state["interventions"].get(&key).is_none() {
            ledger.state["interventions"][&key] = json!({"phase":"planned","report":result});
            ledger.save()?;
        }
        let phase = text(&ledger.state["interventions"][&key]["phase"])?.to_string();
        let current = p.record().await?;
        let expected = &publication["identity"]["source_digest"];
        if phase == "planned" {
            ensure(
                current["revision"] == *rev
                    && current["source_digest"] == *expected
                    && current["enabled"] == true,
                "Refuse to modify unrelated publication",
            )?;
        }
        if (manual || p.policy.value()["auto_rollback"] == true)
            && ledger.state["incumbent_enabled"] == true
        {
            let body = evidence::read(&ledger.root.join("incumbent-package.json"))?;
            ensure(
                ledger.state["incumbent_digest"] == package::package_digest(&body)?
                    && ledger.state["incumbent_digest"] != *expected,
                "Unverified rollback package",
            )?;
            ledger.state["interventions"][&key]["phase"] = json!("restoring");
            ledger.save()?;
            let receipt = p.publish(&body, &ledger.root.join("rollback"), rev).await?;
            result["restored_revision"] = receipt["revision"].clone();
        } else {
            ensure(
                current["source_digest"] == *expected,
                "Refuse to suspend unrelated package",
            )?;
            let disabled = if current["enabled"] == true {
                ensure(
                    phase == "planned",
                    "Unknown suspension outcome; reconcile before retrying",
                )?;
                ledger.state["interventions"][&key]["phase"] = json!("submitting");
                ledger.save()?;
                p.suspend(rev, expected).await?
            } else {
                current
            };
            ensure(
                disabled["enabled"] == false && disabled["source_digest"] == *expected,
                "Suspension not confirmed",
            )?;
            result["suspended"] = json!(true);
        }
        ledger.state["interventions"][&key] = json!({"phase":"confirmed","report":result});
        ledger.save()?;
    }
    evidence::write(&ledger.root.join("monitor.json"), &result)?;
    Ok(result)
}

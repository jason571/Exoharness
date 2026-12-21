// SPDX-License-Identifier: AGPL-3.0-only
//! Diagnostic signals never replace approved training evidence.
use crate::contracts::Policy;
use exoharness_benchmark::{
    ManagementPort, Result, digest, ensure, evidence, list, metrics, number, text,
};
use serde_json::{Value, json};
use std::path::Path;
pub(crate) async fn page(
    client: &dyn ManagementPort,
    owners: &[Value],
    cursor: &mut Value,
) -> Result<Vec<Value>> {
    let mut time = cursor["after"].as_u64().unwrap_or(0);
    let mut id = cursor["id"].as_str().unwrap_or("").to_owned();
    let request = json!({"owners":owners,"after":time,"id":id,"limit":100});
    let data = client
        .api("/v1/trace/observations", Some(&request), "POST", false)
        .await?;
    let rows = list(&data)?;
    ensure(rows.len() <= 100, "Oversized observation page")?;
    for row in rows {
        let next = (number(&row["finished_at"])?, text(&row["id"])?);
        ensure(
            !next.1.is_empty() && next.1.len() <= 256 && next > (time, id.as_str()),
            "Invalid observation order",
        )?;
        time = next.0;
        id = next.1.to_owned();
    }
    *cursor = json!({"after":time,"id":id});
    Ok(rows.clone())
}
pub fn summarize(row: &Value, limit: u64) -> Result<Value> {
    let steps = list(&row["steps"])?;
    let calls = list(&row["model_calls"])?;
    let usage = metrics::usage(calls);
    let tokens = if !calls.is_empty() && usage["unknown_model_calls"] == 0 {
        usage["total_tokens"].as_u64()
    } else {
        None
    };
    let class = if row["status"] == "cancelled" {
        "cancelled"
    } else if steps.len() > 128
        || steps.iter().any(|s| {
            s["state"] != "completed"
                || !matches!(
                    s["outcome"].as_str(),
                    Some(
                        "success"
                            | "failed"
                            | "failed_after_execution"
                            | "rejected_before_execution"
                    )
                )
        })
    {
        "unresolved"
    } else if steps.iter().any(|s| s["denied"] == true) {
        "permission"
    } else if steps.iter().any(|s| s["outage"] == true) {
        "outage"
    } else if row["feedback"] == "dislike" {
        "negative_feedback"
    } else if steps.iter().filter(|s| s["invalid"] == true).count() > 1 {
        "repeated_correction"
    } else if steps.iter().any(|s| s["repeat"] == true) {
        "repeated_call"
    } else if row["status"] != "succeeded" || row["has_output"] != true {
        "needs_diagnosis"
    } else if tokens.is_none() {
        "missing_usage"
    } else if tokens.is_some_and(|n| n > limit) {
        "high_cost"
    } else if steps.iter().any(|s| s["outcome"] != "success") {
        "recovered"
    } else {
        "output_present"
    };
    let tools = steps
        .iter()
        .take(128)
        .map(|s| json!([s["tool"], s["skill"], s["revision"]]))
        .collect::<Vec<_>>();
    Ok(
        json!({"class":class,"tokens":tokens,"pattern":digest(&json!([class,tools])),
  "succeeded":row["status"]=="succeeded" && row["has_output"]==true && !matches!(class,"unresolved"|"permission"|"outage"|"negative_feedback"|"cancelled"),
  "finished_at":row["finished_at"]}),
    )
}
pub async fn collect(client: &dyn ManagementPort, p: &Policy, root: &Path) -> Result<Value> {
    let owners = list(&p.value()["monitor_user_ids"])?;
    ensure(!owners.is_empty(), "Explicit observation owners required")?;
    let dir = root.join("observation");
    let _lock = evidence::Exclusive::acquire(&dir)?;
    let path = dir.join("checkpoint.json");
    let source = client
        .api("/v1/evaluation/identity", None, "GET", false)
        .await?;
    let id = digest(&json!([
        p.sha256(),
        client.origin(),
        text(&source["execution"])?
    ]));
    let mut state = if path.exists() {
        evidence::read(&path)?
    } else {
        json!({"identity":id,"cursor":null,"counts":{},"patterns":{}})
    };
    ensure(
        state["identity"] == id,
        "Observation source or scope changed",
    )?;
    let rows = page(client, owners, &mut state["cursor"]).await?;
    for row in &rows {
        let summary = summarize(row, p.n("monitor_max_tokens"))?;
        let class = text(&summary["class"])?;
        let key = text(&summary["pattern"])?;
        state["counts"][class] = json!(
            state["counts"][class]
                .as_u64()
                .unwrap_or(0)
                .saturating_add(1)
        );
        if !matches!(
            class,
            "cancelled"
                | "unresolved"
                | "permission"
                | "outage"
                | "missing_usage"
                | "needs_diagnosis"
        ) && (state["patterns"].get(key).is_some()
            || state["patterns"].as_object().unwrap().len() < 512)
        {
            let count = state["patterns"][key]["count"]
                .as_u64()
                .unwrap_or(0)
                .saturating_add(1);
            state["patterns"][key] = json!({"count":count,"class":class,"last_tokens":summary["tokens"],"review_required":true});
        }
    }
    evidence::write(&path, &state)?;
    Ok(
        json!({"processed":rows.len(),"counts":state["counts"],"review_patterns":state["patterns"].as_object().unwrap().len(),"model_requests":0}),
    )
}

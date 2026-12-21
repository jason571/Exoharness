// SPDX-License-Identifier: AGPL-3.0-only
//! Management-only excerpts. Only the reviewed abstraction can enter a learner prompt.
use crate::{contracts::safe_text, observation::summarize};
use exoharness_benchmark::{Result, digest, ensure};
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

pub fn redact(s: &str) -> String {
    static SECRET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)authorization|bearer\s|password|passwd|secret|private key|api[ _-]?key|(?:access|refresh)[_-]?token|token\s*[:=]|密码|密钥|口令|验证码|cookie\s*[:=]").unwrap()
    });
    static HANDLE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)https?://\S+|[\w.+-]+@[\w.-]+|(?:user_|session-|run-|artifact-|vid_|sk-|exo[_-])\S+|[a-z0-9_+/=-]{26,}|\+?\d[\d ()-]{6,}\d").unwrap()
    });
    s.lines()
        .map(|line| {
            if SECRET.is_match(line) {
                "[已隐藏]".into()
            } else {
                HANDLE.replace_all(line, "[已隐藏]").into_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn summary(row: &Value, high_cost: u64) -> Result<Value> {
    let s = summarize(row, high_cost)?;
    Ok(
        json!({"id":row["id"],"session":row["session_id"],"time":row["finished_at"],"status":row["status"],
        "feedback":row["feedback"],"class":s["class"],"tokens":s["tokens"],"pattern":s["pattern"]}),
    )
}
pub fn preview(row: &Value, high_cost: u64) -> Result<Value> {
    let mut v = summary(row, high_cost)?;
    let review = &row["review"];
    let exception = &review["exception"];
    let reason = exception["reason"].as_str().unwrap_or("");
    let notice = exception["notice"].as_str().unwrap_or("");
    let failed = row["status"] != "succeeded";
    let steps = row["steps"].as_array().unwrap();
    let cause = if v["class"] == "permission" || notice == "capability_permission_required" {
        "permission"
    } else if v["class"] == "unresolved"
        || row["status"] == "recoverable"
        || notice == "result_pending_verification"
        || reason == "OutcomeUnknown"
    {
        "unresolved"
    } else if failed && (exception["model"] == true || review["model_failed"] == true) {
        "model_failure"
    } else if v["class"] == "outage" || notice == "service_unavailable" {
        "outage"
    } else if matches!(reason, "PersistenceFailed" | "file_transfer_unavailable")
        || exception["source"] == "run_admission"
        || notice == "delivery_unavailable"
    {
        "framework_failure"
    } else if notice == "execution_limit_reached" {
        "budget_limit"
    } else if failed
        && matches!(
            reason,
            "InputRejected" | "UnchangedCorrection" | "MissingExecution" | "InvalidProposal"
        )
    {
        "strategy"
    } else if failed
        && (notice == "tool_call_failed" || steps.iter().any(|s| s["outcome"] != "success"))
    {
        "tool_failure"
    } else if failed || row["has_output"] != true {
        "needs_diagnosis"
    } else if row["feedback"] == "dislike" {
        "negative_feedback"
    } else if row["feedback"] == "like" {
        "positive_feedback"
    } else {
        v["class"].as_str().unwrap_or("needs_diagnosis")
    };
    let learnable = matches!(
        cause,
        "strategy"
            | "negative_feedback"
            | "positive_feedback"
            | "repeated_call"
            | "repeated_correction"
            | "recovered"
            | "high_cost"
    );
    let mut turns = review["turns"].clone();
    for turn in turns.as_array_mut().into_iter().flatten() {
        for key in ["prompt", "answer"] {
            turn[key] = json!(redact(turn[key].as_str().unwrap_or("")));
        }
    }
    let vote = &review["vote"];
    let reason_code = vote["reason"].as_str().filter(|s| {
        matches!(
            *s,
            "incorrect" | "irrelevant" | "incomplete" | "poor_style" | "other"
        )
    });
    let comparison = review["comparison"]["answer"].as_str().map(redact);
    let tools = steps
        .iter()
        .take(16)
        .map(|s| json!({"tool":redact(s["tool"].as_str().unwrap_or("")),"outcome":s["outcome"]}))
        .collect::<Vec<_>>();
    let signals = json!({"cause":cause,"status":row["status"],"feedback":row["feedback"],"reason":reason_code});
    v["signals"] = signals;
    v["learnable"] = json!(learnable);
    v["turns"] = turns;
    v["tools"] = json!(tools);
    v["detail"] = json!(redact(vote["detail"].as_str().unwrap_or("")));
    v["comparison"] = json!(comparison);
    v["fingerprint"] = json!(digest(&json!([v, review["owner"], vote["sequence"]])));
    Ok(v)
}
pub fn material(preview: &Value, train: &str, note: &str) -> Result<Value> {
    ensure(
        preview["learnable"] == true && redact(note) == note,
        "Unsafe review",
    )?;
    safe_text(&json!(note), 400)?;
    Ok(json!({"train_id":train,"signals":preview["signals"],"context_summary":note}))
}

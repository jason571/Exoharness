// SPDX-License-Identifier: AGPL-3.0-only
use exoharness_evolution::{observation, review};
use serde_json::json;

#[test]
fn failures_and_votes_are_distinct() {
    let mut row = json!({"feedback":"dislike","status":"failed","steps":[],"model_calls":[]});
    for (reason, notice, cause) in [
        (
            "InputRejected",
            "capability_permission_required",
            "permission",
        ),
        ("ToolFailed", "tool_call_failed", "tool_failure"),
        ("MissingExecution", "service_unavailable", "outage"),
        ("MissingExecution", "capability_limited", "strategy"),
        (
            "OutcomeUnknown",
            "result_pending_verification",
            "unresolved",
        ),
        (
            "PersistenceFailed",
            "capability_limited",
            "framework_failure",
        ),
        ("TokenBudget", "execution_limit_reached", "budget_limit"),
        ("ModelIncomplete", "capability_limited", "needs_diagnosis"),
    ] {
        row["review"]["exception"] = json!({"reason":reason,"notice":notice});
        let v = review::preview(&row, 10).unwrap();
        assert_eq!(v["signals"]["cause"], cause);
        assert_eq!(v["learnable"], cause == "strategy");
    }
    row["review"]["model_failed"] = json!(true);
    assert_eq!(
        review::preview(&row, 10).unwrap()["signals"]["cause"],
        "model_failure"
    );
    row["status"] = json!("succeeded");
    row["feedback"] = json!("like");
    assert_eq!(review::preview(&row, 10).unwrap()["learnable"], false);
    row["has_output"] = json!(true);
    assert_eq!(
        review::preview(&row, 10).unwrap()["signals"]["cause"],
        "positive_feedback"
    );
    row["feedback"] = json!("regenerate");
    assert_ne!(
        observation::summarize(&row, 10).unwrap()["class"],
        "negative_feedback"
    );
}
#[test]
fn credentials_cannot_be_approved_as_notes() {
    for raw in [
        "https://private.invalid/x",
        "Bearer abc",
        "密码 abc",
        "12345678910",
        "a@sample.org",
        "user_123",
        "sk-abcdefghijk",
        "api_key=abc",
    ] {
        assert!(!review::redact(raw).contains(raw));
        assert!(review::material(&json!({"learnable":true}), "task", raw).is_err());
    }
}

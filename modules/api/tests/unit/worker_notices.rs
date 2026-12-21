use super::failure_notice_code;
use exoharness_agent::StopReason;
#[test]
fn exhausted_execution_budgets_are_not_reported_as_missing_tools_or_permissions() {
    for reason in [
        StopReason::TokenBudget,
        StopReason::ContextBudget,
        StopReason::RecoveryTokenBudget,
        StopReason::ModelBudget,
        StopReason::ToolBudget,
    ] {
        let code = failure_notice_code(Some(&reason), false, None, false);
        assert_eq!(code, "execution_limit_reached");
        assert!(
            !crate::public_chat::notice(code)
                .to_string()
                .contains("管理员")
        );
    }
    assert_eq!(
        failure_notice_code(Some(&StopReason::InputRejected), true, None, false),
        "capability_permission_required"
    );
    assert_eq!(
        failure_notice_code(Some(&StopReason::InputRejected), false, None, true),
        "service_unavailable"
    );
    assert_eq!(
        failure_notice_code(
            Some(&StopReason::ModelIncomplete),
            false,
            Some("Http"),
            false
        ),
        "service_unavailable"
    );
}

#[test]
fn tool_failure_notice_never_blames_task_scope_or_claims_tools_are_absent() {
    for reason in [
        StopReason::InputRejected,
        StopReason::UnchangedCorrection,
        StopReason::ToolFailed,
    ] {
        let code = failure_notice_code(Some(&reason), false, None, false);
        assert_eq!(code, "tool_call_failed");
        let text = crate::public_chat::notice(code).to_string();
        assert!(text.contains("工具调用失败"));
        for misleading in ["缩小", "管理员", "没有可用", "已完成内容"] {
            assert!(!text.contains(misleading));
        }
    }
}

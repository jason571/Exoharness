use super::*;
use serde_json::json;
#[test]
fn account_flags_only_narrow_the_assistant_and_preserve_separate_model_grants() {
    for mask in 0..8 {
        let rights = UserCapabilityPolicy {
            use_skills: mask & 1 != 0,
            use_mcp: mask & 2 != 0,
            use_tools: mask & 4 != 0,
            ..Default::default()
        };
        let mut profile = json!({"access":{"skills":{"mode":"all"},"mcp":{"mode":"selected","ids":["A"]},"tools":{"mode":"all"},"models":{"mode":"selected","ids":["speech"]}}});
        restrict(&mut profile, Some(rights));
        assert_eq!(
            admission::allowed(&profile, "skills", "A"),
            rights.use_skills
        );
        assert_eq!(admission::allowed(&profile, "mcp", "A"), rights.use_mcp);
        assert!(!admission::allowed(&profile, "mcp", "B"));
        assert_eq!(
            admission::allowed(&profile, "tools", crate::SANDBOX_ID),
            rights.use_tools
        );
        assert!(admission::allowed(&profile, "models", "speech"));
        assert!(!admission::allowed(&profile, "models", "unknown"));
    }
}

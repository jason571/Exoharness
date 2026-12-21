// SPDX-License-Identifier: AGPL-3.0-only
#![cfg(unix)]
//! Opt-in live protocol check. Uses a private disposable catalog and a loopback endpoint.
use exoharness_configuration::{Models, local_endpoint};
use exoharness_model_runtime::{CancellationToken, ModelRuntime, RuntimePolicy};
use serde_json::json;
use std::{env, sync::Arc};

#[tokio::test]
#[ignore = "requires an explicitly configured local OpenAI-compatible reasoning model"]
async fn local_reasoning_profiles() {
    let base = env::var("EXOHARNESS_TEST_LLM_BASE").unwrap();
    assert!(local_endpoint(&base));
    let id = env::var("EXOHARNESS_TEST_LLM_ID").unwrap();
    let key = env::var("EXOHARNESS_TEST_LLM_KEY").ok();
    let root = tempfile::Builder::new()
        .permissions({
            use std::os::unix::fs::PermissionsExt;
            std::fs::Permissions::from_mode(0o700)
        })
        .tempdir()
        .unwrap();
    let models = Arc::new(Models::initialize(root.path()).unwrap());
    let provider = json!({"name":"loopback","api":"openai_compatible","base_url":base});
    let runtime = ModelRuntime::new(models.clone(), RuntimePolicy::default()).unwrap();
    for level in ["none", "low", "medium", "high", "xhigh", "none"] {
        let model = json!({
            "name":"test", "provider":"loopback", "model_id":id, "display_name":"Test",
            "enabled":false, "thinking":level, "max_tokens":4096
        });
        let first = models.revision() == 0;
        models
            .save_configuration(
                provider.clone(),
                model,
                if first { key.as_deref() } else { None },
                Some(models.revision()),
            )
            .unwrap();
        let report = runtime
            .test_local("test", CancellationToken::new())
            .await
            .unwrap();
        assert!(report.tested);
        assert_eq!(report.configuration_revision, models.revision());
        println!(
            "effort {level} output tokens {:?}",
            report.usage.and_then(|u| u.output_tokens)
        );
    }
}

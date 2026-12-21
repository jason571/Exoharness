use super::*;

#[test]
fn projector_keeps_owned_delivery_when_replaying_tool_results() {
    let result = json!({
        "structuredContent":{"job_id":"done","status":"completed"},
        "content":[{"type":"text","text":"legacy output"}],
        "_host_saved_artifacts":[{"artifact_id":"artifact-a","filename":"panel.mp4"}],
    });
    let data = call_payload(&result).unwrap();
    assert_eq!(data["status"], "completed");
    assert_eq!(
        data["_host_saved_artifacts"][0]["artifact_id"],
        "artifact-a"
    );
    assert_eq!(
        call_payload(&json!({"content":[{"text":"{\"asset_id\":\"uploaded\"}"}]})).unwrap()["asset_id"],
        "uploaded"
    );
}

#[test]
fn legacy_id_is_stable_and_cannot_supply_a_host_path() {
    let id = "a".repeat(32);
    let (_, run) = ids("example", &id).unwrap();
    assert_eq!(run, format!("example-run-{id}"));
    assert!(ids("example", "../credentials.json").is_err());
}

#[test]
fn pinned_text_allows_only_a_skill_revision_change() {
    let skill = CapabilitySnapshot {
        id: "skill".into(),
        revision: 3,
        grant_revision: 5,
        allowed: true,
        tool_schemas: Default::default(),
    };
    let frozen = vec![
        skill.clone(),
        CapabilitySnapshot {
            id: "mcp".into(),
            ..skill
        },
    ];
    let mut live = frozen.clone();
    live[0].revision += 1;
    assert!(check_capabilities(&frozen, &live, "skill", Some(3)));
    assert!(!check_capabilities(&frozen, &live, "skill", None));
    assert!(!check_capabilities(&frozen, &live, "skill", Some(2)));
    live[0].allowed = false;
    assert!(!check_capabilities(&frozen, &live, "skill", Some(3)));
    live[0].allowed = true;
    live[1].revision += 1;
    assert!(!check_capabilities(&frozen, &live, "skill", Some(3)));
    live[1].revision -= 1;
    live[0].grant_revision += 1;
    assert!(!check_capabilities(&frozen, &live, "skill", Some(3)));
}

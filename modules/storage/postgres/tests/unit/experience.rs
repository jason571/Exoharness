use super::*;
#[test]
fn observations_bound_owners_cursors_and_private_text() {
    let (store, _, _) = database();
    let mut snap = snapshot();
    snap.requires_execution = false;
    let run = turn(&store, "session", "run", &snap);
    store
        .transition_run(
            "owner",
            "session",
            "run",
            run.version,
            RunState::Running,
            None,
        )
        .unwrap();
    let owner = ["owner".to_owned()];
    assert!(store.observations(&owner, 0, "", 10).unwrap().is_empty());
    store
        .finish_chat(
            "owner",
            "session",
            "run",
            json!({"answer":"private-output"}),
            None,
        )
        .unwrap();
    let page = store.observations(&owner, 0, "", 1).unwrap();
    assert_eq!(page.len(), 1);
    assert!(!format!("{page:?}").contains("private-output"));
    assert_eq!(page[0]["id"], "run");
    assert_eq!(page[0]["has_output"], true);
    assert!(page[0].get("session_id").is_none());
    let selected = store
        .assistant_observations(&owner, "assistant", 0, "", 1)
        .unwrap();
    assert_eq!(selected[0]["session_id"], "session");
    assert!(
        store
            .assistant_observations(&owner, "other", 0, "", 1)
            .unwrap()
            .is_empty()
    );
    assert!(!format!("{selected:?}").contains("private-output"));
    let t = page[0]["finished_at"].as_i64().unwrap();
    assert!(store.observations(&owner, t, "run", 1).unwrap().is_empty());
    assert!(
        store
            .observations(&["another".to_owned()], 0, "", 1)
            .unwrap()
            .is_empty()
    );
    assert!(store.observations(&owner, 0, "", 101).is_err());
}
#[test]
fn experience_vector_index_is_version_scoped() {
    let (store, _, _) = database();
    let ids = vec!["a".to_string(), "b".to_string()];
    if store.experience_missing("v1", &ids).unwrap().is_none() {
        assert!(
            std::env::var_os("EXOHARNESS_REQUIRE_VECTOR").is_none(),
            "pgvector required by this suite"
        );
        return;
    }
    let mut a = vec![0.; 1024];
    a[0] = 1.;
    let mut b = vec![0.; 1024];
    b[1] = 1.;
    let scores = store
        .experience_scores(
            "v1",
            &ids,
            &a,
            &[(ids[0].clone(), a.clone()), (ids[1].clone(), b)],
        )
        .unwrap();
    assert_eq!(scores["a"], 1.);
    assert_eq!(scores["b"], 0.);
    assert!(
        store
            .experience_missing("v1", &ids)
            .unwrap()
            .unwrap()
            .is_empty()
    );
    assert_eq!(store.experience_missing("v2", &ids).unwrap().unwrap(), ids);
    assert!(
        store
            .experience_scores("v2", &ids, &a, &[])
            .unwrap()
            .is_empty()
    );
}

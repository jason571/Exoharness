use exoharness_contracts::invocation::InvocationState as I;
use exoharness_storage_postgres::*;
use serde_json::json;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Barrier,
        atomic::{AtomicU64, Ordering},
    },
};
#[path = "unit/mcp_admission.rs"]
mod mcp_admission;
#[path = "unit/history_recall.rs"]
mod history_recall;
#[path = "unit/experience.rs"]
mod experience;
#[path = "unit/scheduler.rs"]
mod scheduler;
#[path = "unit/task_context.rs"]
mod task_context;

fn database() -> (PostgresStore, String, String) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let url=std::env::var("EXOHARNESS_PRO_TEST_DATABASE_URL").expect("real PostgreSQL required; set EXOHARNESS_PRO_TEST_DATABASE_URL to a disposable test database");
    let namespace = format!(
        "pro_test_{}_{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let store = PostgresStore::connect(&url, &namespace).unwrap();
    store.migrate().unwrap();
    (store, url, namespace)
}
fn snapshot() -> ExecutionSnapshot {
    ExecutionSnapshot {
        version: 1,
        assistant_id: "assistant".into(),
        assistant_revision: 2,
        model: ModelSnapshot {
            config_id: "model".into(),
            revision: 3,
            adapter: "mock".into(),
            settings: json!({"temperature":0}),
        },
        capabilities: vec![CapabilitySnapshot {
            id: "cap".into(),
            revision: 7,
            grant_revision: 9,
            allowed: true,
            tool_schemas: BTreeMap::from([(
                "calculate".into(),
                json!({"type":"object","required":["value"]}),
            )]),
        }],
        max_consecutive_identical_calls: 3,
        requires_execution: true,
    }
}
fn turn(
    store: &PostgresStore,
    session: &str,
    run: &str,
    snapshot: &ExecutionSnapshot,
) -> RunRecord {
    store.create_session("owner", session).unwrap();
    store
        .create_turn(CreateTurn {
            owner: "owner",
            session_id: session,
            expected_session_version: store.session_version("owner", session).unwrap(),
            turn_id: &format!("turn-{run}"),
            run_id: run,
            input: "perform task",
            snapshot,
        })
        .unwrap()
}
fn running(store: &PostgresStore) -> RunRecord {
    let run = turn(store, "session", "run", &snapshot());
    store
        .transition_run(
            "owner",
            "session",
            "run",
            run.version,
            RunState::Running,
            None,
        )
        .unwrap()
}
fn intent(id: &str, value: i64) -> InvocationIntent {
    InvocationIntent {
        id: id.into(),
        logical_key: format!("logical-{id}"),
        capability_id: "cap".into(),
        capability_revision: 7,
        tool: "calculate".into(),
        arguments: json!({"value":value}),
    }
}
fn control(
    store: &PostgresStore,
    next: RunState,
    recovery: Option<RecoveryDecision>,
) -> Result<RunRecord> {
    let current = store.run("owner", "session", "run")?;
    store.transition_run("owner", "session", "run", current.version, next, recovery)
}
fn recover(action: RecoveryAction) -> RecoveryDecision {
    RecoveryDecision {
        action,
        code: "test_pause".into(),
        message: "saved".into(),
    }
}
fn sql(url: &str, namespace: &str) -> postgres::Client {
    let mut client = postgres::Client::connect(url, postgres::NoTls).unwrap();
    client
        .batch_execute(&format!("SET search_path={namespace},public"))
        .unwrap();
    client
}

#[test]
fn legacy_schema_is_preserved_and_migration_is_repeatable() {
    let (store, url, ns) = database();
    store.migrate().unwrap();
    let mut client = sql(&url, &ns);
    let count: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema=$1",
            &[&ns],
        )
        .unwrap()
        .get(0);
    let vector:bool=client.query_one("SELECT EXISTS(SELECT FROM pg_extension WHERE extname='vector' AND extnamespace='public'::regnamespace)",&[]).unwrap().get(0);
    let evaluation_id=store.evaluation_namespace().unwrap();
    assert_eq!(count, 42+2*i64::from(vector));
    let extra=client.query_opt("SELECT format_type(atttypid,atttypmod) FROM pg_attribute WHERE attrelid=to_regclass(format('%I.experience_embeddings',current_schema())) AND attname='embedding'", &[]).unwrap();
    assert_eq!(extra.map(|r|r.get::<_,String>(0)),vector.then(||"vector(1024)".to_string()));
    let column=client.query_opt("SELECT format_type(atttypid,atttypmod) FROM pg_attribute WHERE attrelid=to_regclass(format('%I.history_embeddings',current_schema())) AND attname='embedding'", &[]).unwrap();
    assert_eq!(column.map(|r|r.get::<_,String>(0)),vector.then(||"vector(1024)".to_string()));
    for table in [
        "evaluation_namespace",
        "history_excerpts",
        "history_index_progress",
        "execution_runs",
        "execution_external_sessions",
        "execution_external_chat_defaults",
        "execution_external_chat_requests",
        "execution_external_runs",
        "execution_invocations",
        "execution_model_requests",
        "execution_run_artifacts",
        "execution_context_checkpoints",
        "execution_response_actions",
        "knowledge_documents",
        "knowledge_categories",
        "knowledge_libraries",
        "knowledge_library_grants",
        "personal_memories",
    ] {
        assert!(client.query_one("SELECT EXISTS(SELECT 1 FROM information_schema.tables WHERE table_schema=$1 AND table_name=$2)",&[&ns,&table]).unwrap().get::<_,bool>(0));
    }
    client.execute("INSERT INTO execution_sessions(id,title,created_at,updated_at,owner_user_id) VALUES('legacy-session','old title',1,1,'owner')",&[]).unwrap();
    store.migrate().unwrap();
    assert_eq!(store.evaluation_namespace().unwrap(),evaluation_id);
    assert_eq!(
        client
            .query_one(
                "SELECT title FROM execution_sessions WHERE id='legacy-session'",
                &[]
            )
            .unwrap()
            .get::<_, String>(0),
        "old title"
    );
}

#[test]
fn owner_scope_idempotent_turn_and_per_session_concurrency() {
    let (store, _, _) = database();
    let frozen = snapshot();
    let run = turn(&store, "session", "run", &frozen);
    let repeated = store
        .create_turn(CreateTurn {
            owner: "owner",
            session_id: "session",
            expected_session_version: 0,
            turn_id: "turn-run",
            run_id: "run",
            input: "perform task",
            snapshot: &frozen,
        })
        .unwrap();
    assert_eq!(run, repeated);
    assert_eq!(
        store
            .events("owner", "session", "run", 0, 100)
            .unwrap()
            .len(),
        2
    );
    assert!(matches!(
        store.run("other", "session", "run"),
        Err(StoreError::NotFound)
    ));
    assert!(matches!(
        store.create_turn(CreateTurn {
            owner: "owner",
            session_id: "session",
            expected_session_version: run.version,
            turn_id: "other-turn",
            run_id: "other-run",
            input: "another task",
            snapshot: &frozen
        }),
        Err(StoreError::Conflict)
    ));
    assert!(
        turn(&store, "other-session", "other-run", &frozen)
            .state
            .active()
    );
}

#[test]
fn concurrent_claim_is_at_most_once_with_one_committed_event() {
    let (store, _, _) = database();
    running(&store);
    store
        .prepare_invocation("owner", "session", "run", &intent("inv", 1))
        .unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let claims = std::thread::scope(|scope| {
        let workers = (0..2)
            .map(|_| {
                let store = store.clone();
                let barrier = barrier.clone();
                scope.spawn(move || {
                    barrier.wait();
                    store
                        .claim_invocation("owner", "session", "run", "inv")
                        .unwrap()
                })
            })
            .collect::<Vec<_>>();
        workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .filter(|claimed| *claimed)
            .count()
    });
    assert_eq!(claims, 1);
    assert_eq!(
        store
            .invocation("owner", "session", "run", "inv")
            .unwrap()
            .attempts,
        1
    );
    let submitted = store
        .events("owner", "session", "run", 0, 100)
        .unwrap()
        .iter()
        .filter(|e| matches!(e.event, ExecutionEvent::InvocationSubmitted { .. }))
        .count();
    assert_eq!(submitted, 1);
}

#[test]
fn unknown_outcome_survives_reconnect_and_blocks_resume_until_receipt() {
    let (store, url, ns) = database();
    running(&store);
    store
        .prepare_invocation("owner", "session", "run", &intent("inv", 1))
        .unwrap();
    assert!(
        store
            .claim_invocation("owner", "session", "run", "inv")
            .unwrap()
    );
    store
        .resolve_invocation("owner", "session", "run", "inv", I::OutcomeUnknown, None)
        .unwrap();
    control(
        &store,
        RunState::Paused,
        Some(recover(RecoveryAction::Resume)),
    )
    .unwrap();
    let reopened = PostgresStore::connect(&url, &ns).unwrap();
    assert!(matches!(
        control(&reopened, RunState::Running, None),
        Err(StoreError::OutcomeUnknown)
    ));
    reopened
        .resolve_invocation(
            "owner",
            "session",
            "run",
            "inv",
            I::Succeeded,
            Some(json!({"value":1})),
        )
        .unwrap();
    control(&reopened, RunState::Running, None).unwrap();
    assert!(
        !reopened
            .claim_invocation("owner", "session", "run", "inv")
            .unwrap()
    );
    control(&reopened, RunState::Succeeded, None).unwrap();
}

#[test]
fn identical_call_limit_survives_recovery_and_counts_actual_submissions_only() {
    let (store, url, ns) = database();
    running(&store);
    for n in 1..=3 {
        let id = format!("inv{n}");
        store
            .prepare_invocation("owner", "session", "run", &intent(&id, 1))
            .unwrap();
        assert!(
            store
                .claim_invocation("owner", "session", "run", &id)
                .unwrap()
        );
        store
            .resolve_invocation(
                "owner",
                "session",
                "run",
                &id,
                I::RejectedBeforeExecution,
                Some(json!({"invalid":true})),
            )
            .unwrap();
    }
    control(
        &store,
        RunState::Paused,
        Some(recover(RecoveryAction::Resume)),
    )
    .unwrap();
    let reopened = PostgresStore::connect(&url, &ns).unwrap();
    control(&reopened, RunState::Running, None).unwrap();
    reopened
        .prepare_invocation("owner", "session", "run", &intent("inv4", 1))
        .unwrap();
    assert!(matches!(
        reopened.claim_invocation("owner", "session", "run", "inv4"),
        Err(StoreError::RepeatedCall)
    ));
    assert_eq!(
        reopened
            .invocation("owner", "session", "run", "inv4")
            .unwrap()
            .attempts,
        0
    );
    reopened
        .prepare_invocation("owner", "session", "run", &intent("different", 2))
        .unwrap();
    assert!(
        reopened
            .claim_invocation("owner", "session", "run", "different")
            .unwrap()
    );
}

#[test]
fn cancellation_preserves_late_receipt_without_restarting_run() {
    let (store, _, _) = database();
    running(&store);
    store
        .prepare_invocation("owner", "session", "run", &intent("inv", 1))
        .unwrap();
    store
        .claim_invocation("owner", "session", "run", "inv")
        .unwrap();
    control(&store, RunState::Cancelled, None).unwrap();
    let receipt = json!({"file":"artifact://result"});
    store
        .resolve_invocation(
            "owner",
            "session",
            "run",
            "inv",
            I::Succeeded,
            Some(receipt.clone()),
        )
        .unwrap();
    let count = store
        .events("owner", "session", "run", 0, 100)
        .unwrap()
        .len();
    store
        .resolve_invocation(
            "owner",
            "session",
            "run",
            "inv",
            I::Succeeded,
            Some(receipt),
        )
        .unwrap();
    assert_eq!(
        store
            .events("owner", "session", "run", 0, 100)
            .unwrap()
            .len(),
        count
    );
    assert_eq!(
        store.run("owner", "session", "run").unwrap().state,
        RunState::Cancelled
    );
    assert!(matches!(
        store.claim_invocation("owner", "session", "run", "inv"),
        Err(StoreError::Conflict)
    ));
    assert!(matches!(
        store.resolve_invocation(
            "owner",
            "session",
            "run",
            "inv",
            I::Succeeded,
            Some(json!({"different":true}))
        ),
        Err(StoreError::Conflict)
    ));
}

#[test]
fn changed_snapshot_stale_version_and_false_execution_success_are_rejected() {
    let (store, url, ns) = database();
    let run = running(&store);
    assert!(matches!(
        control(&store, RunState::Succeeded, None),
        Err(StoreError::MissingExecution)
    ));
    assert!(matches!(
        store.transition_run(
            "owner",
            "session",
            "run",
            run.version - 1,
            RunState::Failed,
            None
        ),
        Err(StoreError::Conflict)
    ));
    control(
        &store,
        RunState::Paused,
        Some(recover(RecoveryAction::ChangeInput)),
    )
    .unwrap();
    assert!(matches!(
        control(&store, RunState::Running, None),
        Err(StoreError::Conflict)
    ));
    let mut client = sql(&url, &ns);
    let mut changed = snapshot().model;
    changed.revision = 99;
    client
        .execute(
            "UPDATE execution_runs SET model_snapshot_json=$1 WHERE id='run'",
            &[&serde_json::to_string(&changed).unwrap()],
        )
        .unwrap();
    assert!(matches!(
        store.run("owner", "session", "run"),
        Err(StoreError::Conflict)
    ));
}

#[test]
fn rejected_event_insert_rolls_back_claim_and_retry_counter_atomically() {
    let (store, url, ns) = database();
    running(&store);
    store
        .prepare_invocation("owner", "session", "run", &intent("inv", 1))
        .unwrap();
    let before = store.run("owner", "session", "run").unwrap().version;
    let mut client = sql(&url, &ns);
    client.batch_execute("CREATE FUNCTION reject_submission() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN IF NEW.event_type='pro_invocation_submitted' THEN RAISE EXCEPTION 'test write fault'; END IF; RETURN NEW; END $$; CREATE TRIGGER reject_submission BEFORE INSERT ON execution_events FOR EACH ROW EXECUTE FUNCTION reject_submission()").unwrap();
    assert!(matches!(
        store.claim_invocation("owner", "session", "run", "inv"),
        Err(StoreError::Database)
    ));
    let inv = store.invocation("owner", "session", "run", "inv").unwrap();
    assert_eq!(inv.state, I::Prepared);
    assert_eq!(inv.attempts, 0);
    assert_eq!(
        store.run("owner", "session", "run").unwrap().version,
        before
    );
    client
        .batch_execute("DROP TRIGGER reject_submission ON execution_events")
        .unwrap();
    assert!(
        store
            .claim_invocation("owner", "session", "run", "inv")
            .unwrap()
    );
}

#[test]
fn revision_authorization_and_native_arguments_are_enforced_before_preparation() {
    let (store, _, _) = database();
    running(&store);
    let mut call = intent("inv", 1);
    call.capability_revision = 8;
    assert!(matches!(
        store.prepare_invocation("owner", "session", "run", &call),
        Err(StoreError::NotAuthorized)
    ));
    call.capability_revision = 7;
    call.arguments = json!("{\"value\":1}");
    assert!(matches!(
        store.prepare_invocation("owner", "session", "run", &call),
        Err(StoreError::Invalid(_))
    ));
    assert_eq!(
        store
            .events("owner", "session", "run", 0, 100)
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn control_updates_preserve_existing_context_and_do_not_duplicate_arguments() {
    let (store, url, ns) = database();
    running(&store);
    let mut client = sql(&url, &ns);
    let raw: String = client
        .query_one(
            "SELECT context_json FROM execution_context_checkpoints WHERE run_id='run'",
            &[],
        )
        .unwrap()
        .get(0);
    let mut checkpoint: serde_json::Value = serde_json::from_str(&raw).unwrap();
    checkpoint["messages"] = json!([{"role":"user","content":"keep this exact"}]);
    checkpoint["future_field"] = json!({"value":[1,2,3]});
    client
        .execute(
            "UPDATE execution_context_checkpoints SET context_json=$1 WHERE run_id='run'",
            &[&checkpoint.to_string()],
        )
        .unwrap();
    let mut call = intent("inv", 1);
    call.arguments["payload"] = json!("unique payload ".repeat(1000));
    store
        .prepare_invocation("owner", "session", "run", &call)
        .unwrap();
    store
        .claim_invocation("owner", "session", "run", "inv")
        .unwrap();
    let raw: String = client
        .query_one(
            "SELECT context_json FROM execution_context_checkpoints WHERE run_id='run'",
            &[],
        )
        .unwrap()
        .get(0);
    let updated: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(updated["messages"], checkpoint["messages"]);
    assert_eq!(updated["future_field"], checkpoint["future_field"]);
    assert!(
        !updated["_exoharness_pro"]
            .to_string()
            .contains("unique payload")
    );
    assert_eq!(
        store
            .invocation("owner", "session", "run", "inv")
            .unwrap()
            .intent
            .arguments,
        call.arguments
    );
}

#[test]
fn all_unknown_calls_must_be_reconciled_before_resume_is_available() {
    let (store, _, _) = database();
    running(&store);
    for id in ["one", "two"] {
        store
            .prepare_invocation("owner", "session", "run", &intent(id, 1))
            .unwrap();
        store
            .claim_invocation("owner", "session", "run", id)
            .unwrap();
    }
    control(
        &store,
        RunState::Paused,
        Some(recover(RecoveryAction::Resume)),
    )
    .unwrap();
    for (id, action) in [
        ("one", RecoveryAction::ReconcileExternal),
        ("two", RecoveryAction::Resume),
    ] {
        store
            .resolve_invocation(
                "owner",
                "session",
                "run",
                id,
                I::Succeeded,
                Some(json!({"ok":true})),
            )
            .unwrap();
        let paused = store.run("owner", "session", "run").unwrap();
        assert_eq!(paused.state, RunState::Paused);
        assert_eq!(paused.recovery.unwrap().action, action);
    }
    control(&store, RunState::Running, None).unwrap();
}

#[test]
fn legacy_run_without_control_fails_closed_and_remains_unchanged() {
    let (store, url, ns) = database();
    running(&store);
    let mut client = sql(&url, &ns);
    client
        .execute(
            "DELETE FROM execution_context_checkpoints WHERE run_id='run'",
            &[],
        )
        .unwrap();
    let before: (String, i64) = {
        let row = client
            .query_one(
                "SELECT status,last_sequence FROM execution_runs WHERE id='run'",
                &[],
            )
            .unwrap();
        (row.get(0), row.get(1))
    };
    store.migrate().unwrap();
    assert!(matches!(
        store.run("owner", "session", "run"),
        Err(StoreError::MigrationRequired)
    ));
    let row = client
        .query_one(
            "SELECT status,last_sequence FROM execution_runs WHERE id='run'",
            &[],
        )
        .unwrap();
    assert_eq!((row.get::<_, String>(0), row.get::<_, i64>(1)), before);
}

#[test]
fn idle_stores_do_not_reserve_their_entire_connection_capacity() {
    let (_store, url, ns) = database();
    // More than the server's 100 default connections if every eight-slot pool
    // eagerly opens all slots. Keep stores alive simultaneously to test this.
    let stores: Vec<_> = (0..16)
        .map(|_| PostgresStore::connect(&url, &ns).unwrap())
        .collect();
    for store in stores {
        store.create_session("owner", "shared-session").unwrap();
    }
}

#[test]
fn trace_and_chat_events_share_the_same_progress_payload() {
    let (store, _, _) = database();
    running(&store);
    let payload = json!({"type":"tool_progress","tool_call_id":"render-1","progress":42.5,"total":100,"message":"真实服务进度"});
    store
        .chat_event("owner", "session", "run", payload.clone())
        .unwrap();
    let envelopes = store.events("owner", "session", "run", 0, 100).unwrap();
    assert!(
        envelopes.iter().any(
            |event| matches!(&event.event, ExecutionEvent::Chat { payload: p } if p == &payload)
        )
    );
    let trace = store.trace_run("run", 0, 100).unwrap();
    let progress = trace["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["event_type"] == "tool_progress")
        .expect("Trace must decode data.payload, not return null");
    assert_eq!(progress["payload"], payload);
    assert!(
        trace["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event_type"] == "pro_run_created")
    );
}

#[test]
fn migration_locks_are_namespace_scoped_and_same_namespace_remains_serialized() {
    let (first, url, namespace) = database();
    let other_namespace = format!("{namespace}_other");
    let other = PostgresStore::connect(&url, &other_namespace).unwrap();
    let mut blocker = postgres::Client::connect(&url, postgres::NoTls).unwrap();
    let mut guard = blocker.transaction().unwrap();
    // A legacy/global lock from an independent installation must not stop
    // initialization of this test's separate namespace.
    guard
        .query_one("SELECT pg_advisory_xact_lock(4271072001)", &[])
        .unwrap();
    guard
        .query_one(
            "SELECT pg_advisory_xact_lock(hashtextextended($1,4271072001))",
            &[&namespace],
        )
        .unwrap();
    other.migrate().unwrap();
    // The first namespace is genuinely locked: its competing migration must
    // respect the existing lock_timeout and leave the transaction rolled back.
    assert!(matches!(first.migrate(), Err(StoreError::Database)));
    guard.rollback().unwrap();
    first.migrate().unwrap();
    other.health().unwrap();
}

#[test]
fn trace_links_late_validation_errors_without_copying_arguments_between_pages() {
    let (store, _, _) = database();
    running(&store);
    for i in 0..13 {
        store.chat_event("owner", "session", "run", json!({
            "type":"input_rejected","reason":"payload-only detail","tool":"example","tool_call_id":format!("tool-{i}"),
            "arguments":{"private":"payload-only-on-original-page"}
        })).unwrap();
    }
    store
        .finish_chat("owner", "session", "run", json!({}), Some("failed"))
        .unwrap();
    let summary = &store.trace_sessions(Some("session"), 1, 0).unwrap()[0];
    assert_eq!(summary["latest_attention_run_id"], "run");
    assert_eq!(summary["attention_count"], 1);
    assert_eq!(summary["latest_run_id"], "run");
    assert_eq!(summary["status"], "failed");
    assert_eq!(summary["total_tokens"], 0);
    let first = store.trace_run("run", 0, 1).unwrap();
    assert_eq!(first["diagnostics_truncated"], true);
    let refs = first["diagnostic_events"].as_array().unwrap();
    assert_eq!(refs.len(), 12);
    assert_eq!(refs[0]["payload"]["tool_call_id"], "tool-12");
    assert!(
        !first["diagnostic_events"]
            .to_string()
            .contains("payload-only")
    );
    let seq = refs[0]["sequence"].as_u64().unwrap();
    let page = store.trace_run("run", seq - 1, 1).unwrap();
    assert_eq!(
        page["events"][0]["payload"]["arguments"]["private"],
        "payload-only-on-original-page"
    );
    let runs = store.trace_runs("session", 1, 0).unwrap();
    assert!(runs[0].get("model_snapshot_json").is_none());
    assert_eq!(runs[0]["last_sequence"], first["run"]["last_sequence"]);
}

#[test]
fn trace_compact_loads_file_arguments_and_receipts_only_on_demand() {
    let (store, _, _) = database();
    running(&store);
    let mut upload = intent("upload", 1);
    upload.arguments = json!({"data_base64":"x".repeat(1_500_000)});
    let receipt = json!({"output":"y".repeat(40000)});
    for (call, status, result) in [
        (upload, I::Succeeded, receipt.clone()),
        (
            intent("bad", 2),
            I::RejectedBeforeExecution,
            json!({"invalid":true}),
        ),
        (
            intent("big", 3),
            I::RejectedBeforeExecution,
            receipt.clone(),
        ),
    ] {
        store
            .prepare_invocation("owner", "session", "run", &call)
            .unwrap();
        assert!(
            store
                .claim_invocation("owner", "session", "run", &call.id)
                .unwrap()
        );
        store
            .resolve_invocation("owner", "session", "run", &call.id, status, Some(result))
            .unwrap();
    }
    let full = store.trace_run("run", 0, 256).unwrap();
    let compact = store.trace_run_page("run", 0, 256, true).unwrap();
    assert!(compact.to_string().len() < 20000);
    assert_eq!(full["events"], compact["events"]);
    for row in compact["invocations"].as_array().unwrap() {
        let id = row["id"].as_str().unwrap();
        let original = full["invocations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .unwrap();
        assert!(row.get("arguments").is_none());
        assert_eq!(
            row["journal_outcome_status"],
            original["journal_outcome_status"]
        );
        if id == "bad" {
            assert_eq!(row["result"]["invalid"], true);
        } else {
            assert!(row.get("result").is_none());
        }
        for part in ["arguments", "result"] {
            let response = store.trace_invocation_part("run", id, part).unwrap();
            assert_eq!(response["value"], original[part]);
        }
    }
    assert!(matches!(
        store.trace_invocation_part("other", "upload", "arguments"),
        Err(StoreError::NotFound)
    ));
    assert!(matches!(
        store.trace_invocation_part("run", "upload", "anything"),
        Err(StoreError::Invalid(_))
    ));
}

#[test]
fn trace_reconstructs_missing_execution_from_frozen_grants_and_host_receipts() {
    let (store, _, _) = database();
    running(&store);
    store
        .prepare_invocation("owner", "session", "run", &intent("query", 1))
        .unwrap();
    store
        .claim_invocation("owner", "session", "run", "query")
        .unwrap();
    store
        .resolve_invocation(
            "owner",
            "session",
            "run",
            "query",
            I::Succeeded,
            Some(json!({"_host_execution":false,"private":"sensitive server details"})),
        )
        .unwrap();
    store.chat_event("owner","session","run",json!({
        "type":"execution_exception","source":"engine","reason":"MissingExecution","missing_step":"execution"
    })).unwrap();
    store
        .finish_chat("owner", "session", "run", json!({}), Some("failed"))
        .unwrap();
    let page = store.trace_run_page("run", 0, 1, true).unwrap();
    assert_eq!(
        page["diagnostic_events"][0]["payload"]["missing_step"],
        "execution"
    );
    let evidence = &page["run"]["execution_evidence"];
    assert_eq!(evidence["assistant_id"], "assistant");
    assert_eq!(evidence["revision"], 2);
    assert_eq!(evidence["capabilities"], json!(["cap"]));
    assert_eq!(evidence["successful_executions"], 0);
    assert_eq!(evidence["unknown_receipts"], 0);
    assert!(!evidence.to_string().contains("sensitive"));
    assert!(!evidence.to_string().contains("calculate"));
    assert_eq!(
        store.trace_run("run", 0, 256).unwrap()["run"]["execution_evidence"],
        *evidence
    );
}

#[test]
fn session_counters_follow_commits_rollbacks_and_feedback_pages() {
    let (store, url, ns) = database();
    running(&store);
    let mut db = sql(&url, &ns);
    let expected = store.session_version("owner", "session").unwrap();
    assert!(expected > 0);
    let mut tx = db.transaction().unwrap();
    tx.execute(
        "UPDATE execution_runs SET last_sequence=last_sequence+10 WHERE id='run'",
        &[],
    )
    .unwrap();
    assert_eq!(
        tx.query_one(
            "SELECT event_total FROM execution_sessions WHERE id='session'",
            &[]
        )
        .unwrap()
        .get::<_, i64>(0),
        expected as i64 + 10
    );
    tx.rollback().unwrap();
    store.migrate().unwrap();
    assert_eq!(store.session_version("owner", "session").unwrap(), expected);
    for action in ["like", "copy", "clear_feedback", "dislike"] {
        store
            .record_response_feedback("owner", "run", &json!({"event_id":action,"action":action}))
            .unwrap();
        assert_eq!(
            store
                .conversation_feedback("owner", "session", None, 40)
                .unwrap()["run"],
            store.response_feedback("owner", "run").unwrap()
        );
    }
    assert!(
        store
            .conversation_feedback("other", "session", None, 40)
            .is_err()
    );
    assert_eq!(
        store
            .conversation_feedback("owner", "session", Some(1), 40)
            .unwrap(),
        json!({})
    );
    assert_eq!(
        store.conversations("owner", "").unwrap()[0]["turn_count"],
        1
    );
}

#[test]
#[ignore = "explicit large isolated PostgreSQL fixture"]
fn long_conversation_migration_and_recent_history() {
    for count in [100_000_i64, 300_000] {
        let (store, url, ns) = database();
        store.create_session("owner", "long").unwrap();
        let mut db = sql(&url, &ns);
        db.batch_execute(
            "DROP TRIGGER count_session_turns ON execution_turns;
            DROP TRIGGER count_session_events ON execution_runs;
            ALTER TABLE execution_sessions DROP COLUMN turn_total, DROP COLUMN event_total;
            DELETE FROM execution_migrations WHERE version=10;",
        )
        .unwrap();
        db.execute("INSERT INTO execution_turns(id,session_id,ordinal,prompt,history_content,attachments_json,capability_ids_json,status,answer,created_at,updated_at)
          SELECT 't'||i,'long',i,'request','request','[]','[]','succeeded','answer',i,i FROM generate_series(1,$1::bigint) i",&[&count]).unwrap();
        db.execute("INSERT INTO execution_runs(id,session_id,turn_id,attempt,status,actor,created_at,last_sequence)
          SELECT 'r'||ordinal,session_id,id,1,'succeeded','owner',ordinal,3 FROM execution_turns",&[]).unwrap();
        db.batch_execute("ANALYZE execution_turns; ANALYZE execution_runs")
            .unwrap();
        store.migrate().unwrap();
        let index_start=std::time::Instant::now();
        let w=store.history_window("owner","long",count-7,true,None).unwrap();
        assert_eq!(w.sources.iter().map(|s|s.ordinal).collect::<Vec<_>>(),[1,2,3,count-8]);
        eprintln!("turns={count} history_sources={} time={:?}",w.sources.len(),index_start.elapsed());
        let mut legacy = vec![];
        let mut current = vec![];
        let mut details = vec![];
        for _ in 0..11 {
            let start = std::time::Instant::now();
            let before=db.query_one("SELECT (SELECT COUNT(*) FROM execution_turns WHERE session_id=s.id), (SELECT SUM(last_sequence)::bigint FROM execution_runs WHERE session_id=s.id) FROM execution_sessions s WHERE id='long'", &[]).unwrap();
            legacy.push(start.elapsed().as_micros());
            let start = std::time::Instant::now();
            let after = db
                .query_one(
                    "SELECT turn_total,event_total FROM execution_sessions WHERE id='long'",
                    &[],
                )
                .unwrap();
            current.push(start.elapsed().as_micros());
            for n in 0..2 {
                assert_eq!(before.get::<_, i64>(n), after.get::<_, i64>(n));
            }
            let start = std::time::Instant::now();
            let page = store.conversation_detail("owner", "long", None, 8).unwrap();
            details.push(start.elapsed().as_micros());
            assert_eq!(page["turn_count"], count);
            assert_eq!(page["version"], count * 3);
            assert_eq!(page["turns"].as_array().unwrap().len(), 8);
            assert_eq!(page["turns"][0]["ordinal"], count - 7);
            assert_eq!(page["turns"][7]["ordinal"], count);
        }
        legacy.sort();
        current.sort();
        details.sort();
        eprintln!(
            "turns={count} median_us old_totals={} new_totals={} detail8={}",
            legacy[5], current[5], details[5]
        );
        db.batch_execute(&format!("DROP SCHEMA {ns} CASCADE"))
            .unwrap();
    }
}

#[test]
fn file_handoff_checks_current_session_owner_and_run_without_loading_snapshot(){
    let (store,_,_)=database();
    running(&store);
    turn(&store,"other","other-run",&snapshot());
    store.check_run_scope("owner","session","run").unwrap();
    for (owner,session,run) in [("someone","session","run"),("owner","other","run"),("owner","session","other-run")] {
        assert!(store.check_run_scope(owner,session,run).is_err());
    }
}

#[test]
#[ignore="paired timing against disposable local PostgreSQL"]
fn measure_file_handoff_scope() {
    let (store,_,_)=database();
    let mut s=snapshot();
    for i in 1..50 {
        let mut item=s.capabilities[0].clone();
        item.id=format!("service{i}");
        s.capabilities.push(item);
    }
    turn(&store,"session","run",&s);
    let mut pairs=[vec![],vec![]];
    for i in 0..110 {
        for n in [i%2,1-i%2] {
            let t=std::time::Instant::now();
            if n==0 { std::hint::black_box(store.run("owner","session","run").unwrap()); }
            else{store.check_run_scope("owner","session","run").unwrap();}
            if i>=10 {pairs[n].push(t.elapsed().as_micros());}
        }
    }
    for mut v in pairs {v.sort(); println!("handoff p50={} p95={} us",v[49],v[94]);}
}

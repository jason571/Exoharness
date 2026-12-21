// SPDX-License-Identifier: AGPL-3.0-only
#[path = "../../benchmark/tests/support/mod.rs"]
mod support;
use axum::{Router, body::Body, http::Request};
use exoharness_api::{ApiState, ExecutionService, Surface, auth::Credentials, evolution_router};
use exoharness_configuration::{Assistants, Models};
use exoharness_storage_postgres::PostgresStore;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;
const ADMIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const VIEW: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
async fn call(app: &Router, token: &str, method: &str, payload: Value) -> (u16, Value) {
    send(app, 9797, token, method, payload).await
}
async fn send(app: &Router, port: u16, token: &str, method: &str, payload: Value) -> (u16, Value) {
    let url = if method == "POST" {
        "/v1/management/evolution/actions"
    } else {
        "/v1/management/evolution"
    };
    endpoint(app, port, token, method, payload, url).await
}
async fn endpoint(
    app: &Router,
    port: u16,
    token: &str,
    method: &str,
    payload: Value,
    url: &str,
) -> (u16, Value) {
    let req = Request::builder()
        .method(method)
        .uri(url)
        .header("host", format!("127.0.0.1:{port}"))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(payload.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    (
        res.status().as_u16(),
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes())
            .unwrap_or_default(),
    )
}
async fn database(label: &'static str) -> PostgresStore {
    tokio::task::spawn_blocking(move || {
        let db = PostgresStore::connect(
            &std::env::var("EXOHARNESS_PRO_TEST_DATABASE_URL").unwrap(),
            &format!("pro_evo_{label}_{}", std::process::id()),
        )
        .unwrap();
        db.migrate().unwrap();
        db
    })
    .await
    .unwrap()
}
#[tokio::test]
async fn settings_persist_and_deny_stale_unapproved_or_cross_surface_actions() {
    let root = tempfile::tempdir().unwrap();
    let db = database("settings").await;
    let (_stop, stop) = tokio::sync::watch::channel(false);
    let api=ApiState{port:9797,execution:Arc::new(ExecutionService(db)),surface:Surface::Management,stop,credentials:Arc::new(Credentials::from_json(&json!([{"id":"admin","role":"admin","token":ADMIN},{"id":"viewer","role":"chat","token":VIEW}]).to_string()).unwrap())};
    let build = |surface| {
        evolution_router(
            ApiState {
                surface,
                ..api.clone()
            },
            Arc::new(Assistants::empty()),
            Arc::new(Models::empty()),
            root.path().join("evolution"),
        )
    };
    let app = build(Surface::Management);
    assert_eq!(call(&app, VIEW, "GET", Value::Null).await.0, 403);
    assert_eq!(
        call(&build(Surface::Portal), ADMIN, "GET", Value::Null)
            .await
            .0,
        404
    );
    let (status, v) = call(&app, ADMIN, "GET", Value::Null).await;
    assert_eq!(status, 200);
    let mut c = v["settings"].clone();
    assert_eq!(c["learning"], false);
    assert_eq!(c["budget"], 500000);
    for (key, value) in [
        ("job", json!("../auth")),
        ("rounds", json!(0)),
        ("publish", json!(true)),
        ("analysis", json!(true)),
        ("job", json!("unbound_without_assistant")),
        ("hour", json!(24)),
        ("owners", json!(["one", "one"])),
    ] {
        let mut bad = c.clone();
        bad[key] = value;
        assert_eq!(call(&app, ADMIN, "PUT", bad).await.0, 422);
    }
    c["hour"] = json!(7);
    assert_eq!(call(&app, VIEW, "PUT", c.clone()).await.0, 403);
    assert_eq!(call(&app, ADMIN, "PUT", c.clone()).await.0, 200);
    assert_eq!(call(&app, ADMIN, "PUT", c).await.0, 409);
    let (_, v) = call(&build(Surface::Management), ADMIN, "GET", Value::Null).await;
    assert_eq!(v["settings"]["hour"], 7);
    assert_eq!(v["settings"]["revision"], 1);
    for action in ["run", "rollback", "publish", "analyze", "monitor", "shell"] {
        assert_eq!(
            call(
                &app,
                ADMIN,
                "POST",
                json!({"action":action,"revision":1,"job":""})
            )
            .await
            .0,
            422
        );
    }
    assert!(!root.path().join("evolution/admission.json").exists());

    let mut waiting = v["settings"].clone();
    waiting["learning"] = json!(true);
    waiting["hour"] = json!(0);
    let (status, saved) = call(&app, ADMIN, "PUT", waiting.clone()).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(call(&app, ADMIN, "PUT", waiting).await.0, 409);
    let reopened = build(Surface::Management);
    let persisted = call(&reopened, ADMIN, "GET", Value::Null).await.1;
    assert_eq!(persisted["learning_status"], "waiting_job");
    assert_eq!(persisted["settings"], saved);
    assert_eq!(persisted["reserved"], 0);
    assert_eq!(persisted["settings"]["publish"], false);
    for action in ["run", "publish", "monitor", "rollback"] {
        let payload = json!({"action":action,"revision":saved["revision"],"job":""});
        assert_eq!(call(&app, ADMIN, "POST", payload).await.0, 422);
    }
    for field in ["analysis", "publish"] {
        let mut bad = saved.clone();
        bad[field] = json!(true);
        assert_eq!(call(&app, ADMIN, "PUT", bad).await.0, 422);
    }

    // Only display the reviewed job projection. A broken sibling cannot hide it.
    use exoharness_benchmark::evidence;
    let dir = root.path().join("evolution");
    let queue = dir.join("approved");
    let state = dir.join("state/pricing");
    evidence::private_dir(&queue).unwrap();
    evidence::private_dir(&state).unwrap();
    let policy = dir.join("policy.json");
    let auth = dir.join("auth.json");
    evidence::write(
        &auth,
        &json!({
            "management_origin":"http://127.0.0.1:9797","assistant_id":"reviewer",
            "token":"never-expose-credentials"
        }),
    )
    .unwrap();
    evidence::write(
        &policy,
        &json!({
            "version":1,"id":"pricing","group":"pricing","skill_name":"experience-pricing",
            "description":"Reviewed pricing procedures", "baseline_binary_sha256":"a".repeat(64),
            "suite_sha256":"b".repeat(64),"max_tokens":400000
        }),
    )
    .unwrap();
    evidence::write(
        &queue.join("pricing.json"),
        &json!({
            "version":1,"id":"pricing","policy":policy,"suite":dir.join("suite.json"),
            "baseline_auth":auth,"canary_auth":auth,"publication_auth":auth,"input_root":dir
        }),
    )
    .unwrap();
    evidence::write(&queue.join("broken.json"), &json!({})).unwrap();
    evidence::write(
        &state.join("evolution.json"),
        &json!({
            "phase":"learning","charges":{"one":12,"two":13},
            "rounds":[{"id":"round1","phase":"awaiting_validation_review"}]
        }),
    )
    .unwrap();
    let (status, view) = call(&app, ADMIN, "GET", Value::Null).await;
    assert_eq!(status, 200);
    assert_eq!(view["invalid_jobs"], 1);
    assert_eq!(view["learning_status"], "waiting_job");
    assert_eq!(view["settings"]["job"], "");
    if std::env::var_os("EXOHARNESS_TEST_EVOLUTION_SCHEDULE").is_some() {
        tokio::time::sleep(std::time::Duration::from_secs(63)).await;
        let checked = call(&app, ADMIN, "GET", Value::Null).await.1;
        assert_eq!(checked["learning_status"], "waiting_job");
        assert!(checked["schedule"].is_null());
        assert_eq!(checked["reserved"], 0);
    }
    assert!(!dir.join("admission.json").exists());
    assert!(!dir.join("schedule.json").exists());
    let job = &view["jobs"][0];
    assert_eq!(job["phase"], "awaiting_validation_review");
    assert_eq!(job["skill"], "skill:global:_:experience-pricing");
    assert_eq!(job["charged"], 25);
    assert!(!view.to_string().contains("never-expose-credentials"));
    assert!(!view.to_string().contains(dir.to_str().unwrap()));
}

#[tokio::test]
async fn console_runs_reviewed_job_then_publishes_and_restores_exact_incumbent() {
    reviewed_lifecycle("job", false).await;
}

#[tokio::test]
#[ignore = "waits for the real minute tick on an isolated PostgreSQL database"]
async fn binding_after_waiting_runs_only_the_approved_job_on_schedule() {
    reviewed_lifecycle("scheduled", true).await;
}

async fn reviewed_lifecycle(namespace: &'static str, train_on_schedule: bool) {
    use exoharness_benchmark::{Management, Suite, evidence};
    use exoharness_evolution::{
        contracts::Policy, package, publisher::Publisher, trajectories::Trajectories,
    };
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("evolution");
    evidence::private_dir(&root).unwrap();
    let tasks:Vec<_>=["train","validation","test"].into_iter().map(|split|json!({
        "id":format!("{split}_task"),"split":split,"group":"pricing",
        "turns":[format!("Compute {split} amount")],"checks":[{"kind":"json_equals","fields":{"amount":42}}]
    })).collect();
    let suite = Suite::parse(json!({"version":1,"id":"console_fixture","tasks":tasks})).unwrap();
    let candidate = json!({"version":1,"suite_sha256":suite.sha256(),"rules":[{
        "group":"pricing","sources":["train_task"],"when":"A pricing task is requested.",
        "action":"Apply the confirmed multiplier to the amount.","unless":"Required values are missing."
    }]});
    let baseline = support::Fixture::start(100, candidate.clone()).await;
    let canary = support::Fixture::start(1, candidate.clone()).await;
    let target = support::Fixture::start(100, candidate.clone()).await;
    let port = target.origin.rsplit(':').next().unwrap().parse().unwrap();
    let auth = baseline.auth(&root.join("base.json"));
    canary.auth(&root.join("canary.json"));
    target.auth(&root.join("target.json"));
    let policy = Policy::parse(json!({
       "version":1,"id":"pricing_v1","group":"pricing","skill_name":"experience-pricing",
       "description":"Reviewed pricing procedures","baseline_binary_sha256":auth["runtime_version"],
       "suite_sha256":suite.sha256(),"run_reservation":1000,"max_tokens":100000,
       "supervision":"fewshot","publish":false
    }))
    .unwrap();
    let mut previous = candidate.clone();
    previous["rules"][0]["action"] = json!("Check the requested price.");
    let body = package::compile(
        &policy,
        &suite,
        &previous,
        "round-0",
        &[],
        &Trajectories::default(),
    )
    .unwrap();
    for file in ["base", "target"] {
        let management = Management::new(&root.join(format!("{file}.json"))).unwrap();
        Publisher::new(&management, &policy)
            .publish(&body, &root.join(file), &Value::Null)
            .await
            .unwrap();
    }
    let original = target.state.lock().unwrap().record["source_digest"].clone();
    evidence::write(&root.join("policy.json"), policy.value()).unwrap();
    evidence::write(&root.join("suite.json"), suite.value()).unwrap();
    evidence::write(&root.join("approved/pricing.json"),&json!({
       "version":1,"id":"pricing","policy":root.join("policy.json"),"suite":root.join("suite.json"),
       "input_root":root,"baseline_auth":root.join("base.json"),"canary_auth":root.join("canary.json"),
       "publication_auth":root.join("target.json")
    })).unwrap();
    let assistants = Arc::new(Assistants::initialize(&root.join("profiles")).unwrap());
    assistants.create("fixture",json!({"display_name":"Console fixture","avatar_text":"T","avatar":null,
        "description":"Test assistant","system_prompt":"Fixture","skill_ids":[],
        "access":{"skills":{"mode":"all"},"mcp":{"mode":"none"},"tools":{"mode":"none"},"models":{"mode":"none"},"published":true}
    }),true,true).unwrap();
    let (_stop, stop) = tokio::sync::watch::channel(false);
    let db = database(namespace).await;
    let seed = db.clone();
    tokio::task::spawn_blocking(move||{
        use exoharness_storage_postgres::*;
        let mut snapshot=ExecutionSnapshot{version:1,assistant_id:"fixture".into(),assistant_revision:1,
            model:ModelSnapshot{config_id:"model".into(),revision:1,adapter:"mock".into(),settings:json!({})},
            capabilities:vec![],max_consecutive_identical_calls:3,requires_execution:false};
        for (user,session,id,prompt,answer) in [
            ("owner","success","ref","Calculate amount","reference price"),
            ("other","secret","other","Calculate amount","outside account"),
            ("owner","multi","first","Apply rebate","early reply"),
            ("owner","multi","diff","Other role","different assistant"),
            ("owner","multi","target","Calculate amount","bad price, contact raw@example.org"),
            ("owner","multi","later","Next request","future reply"),
            ("owner","broken","bad","Calculate amount",""),
            ("owner","missing","strategy","Calculate amount",""),
        ]{
            if !matches!(id,"diff"|"target"|"later"){seed.create_session(user,session).unwrap();}
            snapshot.assistant_id=if id=="diff"{"someone"}else{"fixture"}.into();
            let run=seed.create_turn(CreateTurn{owner:user,session_id:session,expected_session_version:seed.session_version(user,session).unwrap(),turn_id:&format!("turn-{id}"),run_id:id,input:prompt,snapshot:&snapshot}).unwrap();
            seed.transition_run(user,session,id,run.version,RunState::Running,None).unwrap();
            if answer.is_empty(){seed.chat_event(user,session,id,json!({"type":"execution_exception","severity":"error","reason":if id=="bad"{"PersistenceFailed"}else{"MissingExecution"}})).unwrap();}
            seed.finish_chat(user,session,id,json!({"answer":answer}),answer.is_empty().then_some("failed")).unwrap();
        }
        for (run,action) in [("ref","like"),("target","like"),("target","dislike"),("target","copy"),("bad","dislike")]{
            seed.record_response_feedback("owner",run,&json!({"event_id":format!("{run}-{action}"),"action":action,"reason":"incorrect","detail":"missed rebate\npassword=private"})).unwrap();
        }
    }).await.unwrap();
    let app = evolution_router(
        ApiState {
            port,
            execution: Arc::new(ExecutionService(db.clone())),
            surface: Surface::Management,
            stop,
            credentials: Arc::new(
                Credentials::from_json(
                    &json!([{"id":"admin","role":"admin","token":ADMIN},{"id":"viewer","role":"chat","token":VIEW}]).to_string(),
                )
                .unwrap(),
            ),
        },
        assistants,
        Arc::new(Models::empty()),
        root,
    );
    let request = |method, body| send(&app, port, ADMIN, method, body);
    let mut c = request("GET", Value::Null).await.1["settings"].clone();
    c["owners"] = json!(["owner"]);
    c["assistant"] = json!("fixture");
    c["learning"] = json!(true);
    c["hour"] = json!(0);
    let (code, mut c) = request("PUT", c).await;
    assert_eq!(code, 200);
    let waiting = request("GET", Value::Null).await.1;
    assert_eq!(waiting["learning_status"], "waiting_job");
    assert_eq!(waiting["jobs"][0]["id"], "pricing");
    assert_eq!(waiting["settings"]["job"], "");
    assert_eq!(waiting["reserved"], 0);
    assert_eq!(request("POST", json!({"action":"run","revision":1,"job":""})).await.0, 422);
    assert!(baseline.state.lock().unwrap().learner_prompts.is_empty());
    let before = endpoint(
        &app,
        port,
        ADMIN,
        "GET",
        Value::Null,
        "/v1/management/evolution/samples?run=ref",
    )
    .await
    .1;
    let (code,_)=endpoint(&app,port,ADMIN,"POST",json!({"action":"select","run":"ref","revision":before["revision"],"version":before["version"],"fingerprint":before["fingerprint"]}),"/v1/management/evolution/samples").await;
    assert_eq!(code, 200);
    c["job"] = json!("pricing");
    c["budget"] = json!(99999);
    assert_eq!(request("PUT", c.clone()).await.0, 422);
    let check_schedule = train_on_schedule || std::env::var_os("EXOHARNESS_TEST_EVOLUTION_SCHEDULE").is_some();
    c["learning"] = json!(check_schedule);
    if check_schedule {
        c["hour"] = json!(0);
        c["analysis"] = json!(true);
        c["learning"] = json!(true);
        c["threshold"] = json!(if train_on_schedule { 1 } else { 2 });
    }
    c["budget"] = json!(100000);
    let (code, v) = request("PUT", c).await;
    assert_eq!(code, 200, "{v}");
    if check_schedule {
        assert_eq!(request("GET", Value::Null).await.1["learning_status"], "bound");
    }
    let action = |name| json!({"revision":2,"job":"pricing","action":name});
    assert_eq!(request("POST", action("publish")).await.0, 422);
    let get = |q: &'static str| endpoint(&app, port, ADMIN, "GET", Value::Null, q);
    let post = |v| {
        endpoint(
            &app,
            port,
            ADMIN,
            "POST",
            v,
            "/v1/management/evolution/samples",
        )
    };
    const TARGET: &str = "/v1/management/evolution/samples?run=target";
    assert_eq!(
        endpoint(&app, port, VIEW, "GET", Value::Null, TARGET)
            .await
            .0,
        403
    );
    assert_eq!(
        get("/v1/management/evolution/samples?run=other").await.0,
        404
    );
    assert_eq!(
        get("/v1/management/evolution/samples?run=diff").await.0,
        404
    );
    let (status, list) = get("/v1/management/evolution/samples?filter=dislike").await;
    assert_eq!(status, 200, "{list}");
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    assert!(!list.to_string().contains("bad price"));
    assert_eq!(
        get("/v1/management/evolution/samples?filter=like").await.1["items"][0]["id"],
        "ref"
    );
    let (status, detail) = get(TARGET).await;
    assert_eq!(status, 200, "{detail}");
    assert_eq!(detail["turns"].as_array().unwrap().len(), 2, "{detail}");
    assert_eq!(detail["turns"][0]["answer"], "early reply");
    assert_eq!(detail["comparison"], "reference price");
    assert_eq!(detail["training"], json!(["train_task"]));
    assert_eq!(detail["signals"]["reason"], "incorrect");
    for text in [
        "raw@example",
        "private",
        "outside account",
        "different assistant",
        "future reply",
    ] {
        assert!(!detail.to_string().contains(text))
    }
    let decide = |v: &Value, name: &str| json!({"run":v["id"],"revision":v["revision"],"version":v["version"],"fingerprint":v["fingerprint"],"action":name,"note":"Retain the earlier discount when calculating the final amount.","train_id":"train_task"});
    let bad = get("/v1/management/evolution/samples?run=bad").await.1;
    assert_eq!(bad["signals"]["cause"], "framework_failure", "{bad}");
    assert_eq!(post(decide(&bad, "select")).await.0, 422);
    let strategy = get("/v1/management/evolution/samples?run=strategy").await.1;
    assert_eq!(strategy["signals"]["cause"], "strategy", "{strategy}");
    assert_eq!(post(decide(&strategy, "ignore")).await.0, 200);
    assert_eq!(post(decide(&detail, "select")).await.0, 409);
    let liked = get("/v1/management/evolution/samples?run=ref").await.1;
    assert_eq!(liked["entry"]["status"], "selected");
    let selected = get("/v1/management/evolution/samples?run=ref").await.1;
    assert_eq!(post(decide(&selected, "approve")).await.0, 200);
    let changed = db.clone();
    tokio::task::spawn_blocking(move || {
        changed
            .record_response_feedback(
                "owner",
                "ref",
                &json!({"event_id":"clear","action":"clear_feedback"}),
            )
            .unwrap()
    })
    .await
    .unwrap();
    assert_eq!(request("POST", action("run")).await.0, 409);
    assert!(
        get("/v1/management/evolution/samples?filter=like").await.1["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        post(decide(
            &get("/v1/management/evolution/samples?run=ref").await.1,
            "restore"
        ))
        .await
        .0,
        200
    );
    assert_eq!(post(decide(&get(TARGET).await.1, "select")).await.0, 200);
    let selected = get(TARGET).await.1;
    let mut wrong = decide(&selected, "approve");
    wrong["train_id"] = json!("test_task");
    assert_eq!(post(wrong).await.0, 422);
    let mut unsafe_note = decide(&selected, "approve");
    unsafe_note["note"] = json!("Avoid raw@example.org");
    assert_eq!(post(unsafe_note).await.0, 422);
    assert_eq!(post(decide(&selected, "approve")).await.0, 200);
    // Two runs share the same dislike pattern, but only one was approved.
    // Exercise the real one-minute scheduler only when explicitly requested.
    if check_schedule {
        let state = tokio::time::timeout(std::time::Duration::from_secs(85), async {
            loop {
                let v = request("GET", Value::Null).await.1;
                if v["schedule"]["status"].is_string() && v["busy"] == false {
                    break v;
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        })
        .await
        .unwrap();
        if train_on_schedule {
            assert_eq!(state["schedule"]["status"], "complete", "{state}");
            assert_eq!(state["reserved"], 100000);
            assert_eq!(state["jobs"][0]["phase"], "validated");
            assert_eq!(baseline.state.lock().unwrap().learner_prompts.len(), 1);
            assert_eq!(target.state.lock().unwrap().imports, 1);
            return;
        }
        assert_eq!(state["schedule"]["status"], "waiting_samples", "{state}");
        assert!(
            state["signals"]["groups"]
                .as_object()
                .unwrap()
                .values()
                .any(|g| g["class"] == "negative_feedback" && g["count"] == 2)
        );
        assert_eq!(state["reserved"], 0);
        assert!(baseline.state.lock().unwrap().learner_prompts.is_empty());
    }
    for (name, phase) in [
        ("run", "validated"),
        ("publish", "published"),
        ("rollback", "published"),
    ] {
        let (code, response) = request("POST", action(name)).await;
        assert!([200, 202].contains(&code), "{response}");
        if code == 202 && name == "run" {
            assert_eq!(request("POST", action(name)).await.0, 422);
        }
        let view = tokio::time::timeout(std::time::Duration::from_secs(300), async {
            loop {
                let (code, v) = request("GET", Value::Null).await;
                assert_eq!(code, 200);
                if v["busy"] == false {
                    break v;
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(view["reserved"], 100000);
        let job = &view["jobs"][0];
        assert_eq!(job["phase"], phase, "{job}");
        assert!(job["charged"].as_u64().unwrap() > 0);
        assert_eq!(job["reports"]["test"]["retain"], true);
        assert!(job["experience"]["rules"].is_array());
        let state = target.state.lock().unwrap();
        assert_eq!(state.record["source_digest"] == original, name != "publish");
        if name == "rollback" {
            assert_eq!(job["monitor"]["restored_revision"], 3);
        }
    }
    let prompts = &baseline.state.lock().unwrap().learner_prompts;
    assert!(prompts[0].contains("Retain the earlier discount"));
    assert!(prompts[0].contains("negative_feedback"));
    for text in [
        "bad price",
        "early reply",
        "missed rebate",
        "raw@example",
        "reference price",
    ] {
        assert!(!prompts[0].contains(text))
    }
    assert_eq!(target.state.lock().unwrap().imports, 3);
}

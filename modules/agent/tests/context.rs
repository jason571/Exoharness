use exoharness_agent::text_request;
use exoharness_contracts::model::Message;
use serde_json::json;
#[test]
fn context_keeps_failed_request_without_claiming_partial_answer_is_successful() {
    let request = text_request(
        "identity",
        &json!({"turns":[
        {"prompt":"old","answer":"a","status":"succeeded"},
        {"prompt":"bad","answer":"partial","status":"failed"}]}),
        "now",
        1024,
    )
    .unwrap();
    assert_eq!(request.messages.len(), 6);
    assert!(matches!(&request.messages[3],Message::User{text} if text=="bad"));
    assert!(
        matches!(&request.messages[4],Message::Assistant{text,..} if text.contains("unfinished") && !text.contains("partial"))
    );
    assert!(matches!(&request.messages[5],Message::User{text} if text=="now"));
}

#[test]
fn latest_eight_turns_keep_failed_question_and_exclude_cancelled_and_running_work() {
    let mut turns: Vec<_> = (0..1000)
        .map(|n| json!({"prompt":format!("old-{n}"),"answer":"ok","status":"succeeded"}))
        .collect();
    turns
        .push(json!({"prompt":"original multiplication question","answer":null,"status":"failed"}));
    turns.push(json!({"prompt":"cancelled task","answer":"unfinished","status":"cancelled"}));
    turns.push(json!({"prompt":"running task","answer":null,"status":"running"}));
    let request = text_request("system", &json!({"turns":turns}), "继续生成", 1024).unwrap();
    let text = serde_json::to_string(&request).unwrap();
    assert!(text.contains("original multiplication question"));
    assert!(!text.contains("old-0"));
    assert!(!text.contains("cancelled task"));
    assert!(!text.contains("running task"));
    assert!(request.messages.len() <= 18);
}
#[test]
fn user_visible_partial_answer_remains_context_without_claiming_task_completion() {
    let request=text_request("system",&json!({"turns":[{"prompt":"multiplication question","answer":"13×24=312; animation unavailable","status":"failed","response":{"partial_result":true}}]}),"Why 13?",1024).unwrap();
    let text = serde_json::to_string(&request).unwrap();
    assert!(text.contains("13×24=312"));
    assert!(text.contains("unfinished"));
}
#[test]
fn oversized_history_is_omitted_not_sliced_and_newest_prompt_is_exact() {
    let request = text_request(
        "identity",
        &json!({"turns":[{"prompt":"x","answer":"a".repeat(40000),"status":"succeeded"}]}),
        "{\"must_remain\":true}",
        1024,
    )
    .unwrap();
    assert_eq!(request.messages.len(), 2);
    assert!(matches!(&request.messages[1],Message::User{text} if text=="{\"must_remain\":true}"));
}

#[test]
fn followup_retains_latest_public_file_handle_without_urls_or_internal_artifacts() {
    let id = format!("artifact-{}", "a".repeat(64));
    let hidden = format!("artifact-{}", "b".repeat(64));
    let file = json!({"id":id,"filename":"report.docx","content_type":"application/octet-stream","url":"private-link","relative_path":"private-path"});
    for answer in ["done".to_string(), "oversize".repeat(6000)] {
        let history = json!({"turns":[{"status":"succeeded","prompt":"make a report","answer":answer,"response":{"artifacts":[file,
            {"id":hidden,"filename":"draft","content_type":"text/plain","artifact_visibility":"internal"},
            {"id":"mcp-artifact-raw","filename":"remote","content_type":"text/plain"}]}}]});
        let request = text_request("system", &history, "edit that file", 2048).unwrap();
        let projected = serde_json::to_string(&request).unwrap();
        assert!(projected.contains(&id) && projected.contains("report.docx"));
        for secret in [
            &hidden,
            "private-link",
            "private-path",
            "mcp-artifact-raw",
            "oversize",
        ] {
            assert!(!projected.contains(secret));
        }
        assert!(
            matches!(request.messages.last(),Some(Message::User{text}) if text=="edit that file")
        );
    }
}

#[test]
fn a_failed_followup_keeps_previous_audio_handle_and_handoff_contract() {
    let id = format!("artifact-{}", "c".repeat(64));
    let history = json!({"turns":[
        {"status":"succeeded","prompt":"song","answer":"lyrics".repeat(5440),
            "response":{"artifacts":[{"id":id,"filename":"song.mp3","content_type":"audio/mpeg","url":"private-link"}]}},
        {"status":"failed","prompt":"make the MV","answer":"bad-url"}
    ]});
    let request = text_request("system", &history, "continue", 2048).unwrap();
    let projected = serde_json::to_string(&request).unwrap();
    assert!(projected.contains(&id) && projected.contains("*_url"));
    assert!(projected.contains("unfinished") && projected.contains("song.mp3"));
    assert!(!projected.contains("private-link") && !projected.contains("bad-url"));
}

#[test]
fn repeated_delivery_cards_do_not_evict_other_cross_turn_files() {
    let make = |c: &str| json!({"id":format!("artifact-{}",c.repeat(64)),"filename":format!("{c}.mp3"),"content_type":"audio/mpeg"});
    let mut cards = vec![make("a"); 10];
    cards.push(make("b"));
    let h = json!({"turns":[{"status":"succeeded","prompt":"audio","answer":"saved","response":{"artifacts":cards}}]});
    let text =
        serde_json::to_string(&text_request("system", &h, "use both", 2048).unwrap()).unwrap();
    assert_eq!(text.matches("a.mp3").count(), 1);
    assert_eq!(text.matches("b.mp3").count(), 1);
}

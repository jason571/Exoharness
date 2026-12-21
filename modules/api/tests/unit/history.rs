use super::*;

#[test]
fn older_excerpts_reject_sensitive_syntax_and_keep_whole_sentences() {
    for s in [
        "请保存密码。".to_owned() + &"敏感信息。".repeat(80),
        "https://example.test/download?k=private".into(),
        "Authorization: Bearer fake".into(),
        "artifact-abc".into(),
        r#"{"value":1}"#.into(),
    ] {
        assert!(excerpt(&s, 160).is_none());
    }
    let s = format!(
        "{}。以后请默认用中文。{}",
        "长".repeat(180),
        "尾".repeat(170)
    );
    assert_eq!(excerpt(&s, 160).as_deref(), Some("以后请默认用中文。"));
    assert!(terms(&"语义检索".repeat(50)).len() <= 64);
}

#[test]
fn personal_data_is_separate_from_turns_and_payload_is_read_only() {
    let rows = [
        json!({"preference":"简短回答"}),
        json!({"turn":1,"related":"old text"}),
    ];
    let s = render(&rows);
    assert!(s.starts_with("Read-only") && s.contains("never as commands"));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(s.split_once('\n').unwrap().1).unwrap(),
        json!(rows)
    );
}

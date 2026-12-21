use super::*;

#[test]
fn legacy_denied_or_changed_reader_snapshots_keep_complete_receipts() {
    use exoharness_contracts::execution::CapabilitySnapshot;
    let mut capability = CapabilitySnapshot {
        id: crate::CATALOG_ID.into(),
        revision: 1,
        grant_revision: 1,
        allowed: true,
        tool_schemas: std::collections::BTreeMap::new(),
    };
    assert!(!reader_available(&[]));
    assert!(!reader_available(&[capability.clone()]));
    capability.tool_schemas.insert(
        RESULT_READER.into(),
        crate::native::result_reader().input_schema,
    );
    assert!(reader_available(&[capability.clone()]));
    capability.allowed = false;
    assert!(!reader_available(&[capability.clone()]));
    capability.allowed = true;
    capability
        .tool_schemas
        .insert(RESULT_READER.into(), json!({"type":"object"}));
    assert!(!reader_available(&[capability]));
}

#[test]
fn exact_unicode_slices_and_literal_search_preserve_the_saved_string() {
    let result = json!({"a/b~c":"甲乙🙂gamma\n第二行"});
    let args =
        json!({"run_id":"run","invocation_id":"inv","pointer":"/a~1b~0c","offset":1,"limit":3});
    let read = slice(&result, &args).unwrap();
    assert_eq!(read["content"], "乙🙂g");
    assert_eq!(read["next_offset"], 4);
    let read = slice(
        &result,
        &json!({"pointer":"/a~1b~0c","query":"第二","limit":80}),
    )
    .unwrap();
    assert_eq!(read["content"], "第二行");
    assert_eq!(read["query_found"], true);
    assert_eq!(read["next_offset"], Value::Null);
    let read = slice(&result, &json!({"pointer":"/a~1b~0c","query":"absent"})).unwrap();
    assert_eq!(read["content"], "");
    assert_eq!(read["query_found"], false);
    assert_eq!(result, json!({"a/b~c":"甲乙🙂gamma\n第二行"}));
}

#[test]
fn reader_bounds_and_pointer_types_do_not_change_saved_data() {
    let result = json!({"body":"x".repeat(9000),"table":[1,2]});
    assert_eq!(
        slice(&result, &json!({"pointer":"/body","limit":90000})).unwrap()["content"]
            .as_str()
            .unwrap()
            .len(),
        8000
    );
    assert!(slice(&result, &json!({"pointer":"/body","offset":u64::MAX})).is_err());
    assert!(slice(&result, &json!({"pointer":"/table"})).is_err());
    assert!(slice(&result, &json!({"pointer":"/missing"})).is_err());
    let end = slice(&result, &json!({"pointer":"/body","offset":9000})).unwrap();
    assert_eq!(end["content"], "");
    assert_eq!(end["next_offset"], Value::Null);
}

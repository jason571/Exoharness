use super::*;

fn package(items: &[(&str, &str, &str)]) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    let resources: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(n, (term, text, _))| {
            let path = format!("references/{n}.md");
            files.insert(path.clone(), text.as_bytes().to_vec());
            json!({"id":format!("r{n}"),"path":path,"terms":[term],
            "sha256":format!("{:x}", Sha256::digest(text.as_bytes()))})
        })
        .collect();
    files.insert(
        INDEX.into(),
        json!({"version":1,"resources":resources})
            .to_string()
            .into_bytes(),
    );
    files
}

#[test]
fn selects_relevant_complete_resources_and_no_fallback() {
    let files = package(&[
        ("视频", "video workflow", ""),
        ("ppt", "slide workflow", ""),
    ]);
    let result = select(&files, "请生成一个视频").unwrap();
    assert_eq!(result["resources"].as_array().unwrap().len(), 1);
    assert_eq!(result["resources"][0]["content"], "video workflow");
    assert_eq!(
        select(&files, "PPT report").unwrap()["resources"][0]["content"],
        "slide workflow"
    );
    assert!(
        select(&files, "appts").unwrap()["resources"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        select(&files, "music").unwrap()["resources"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn selection_is_bounded_stable_and_never_truncates_a_resource() {
    let files = package(&[
        ("视频", "first", ""),
        ("视频", "second", ""),
        ("视频", "third", ""),
    ]);
    let result = select(&files, "视频").unwrap();
    assert_eq!(result["resources"].as_array().unwrap().len(), 2);
    assert_eq!(result, select(&files, "视频").unwrap());
    let large = "字".repeat(2000);
    let files = package(&[("视频", &large, ""), ("视频", &large, "")]);
    let result = select(&files, "视频").unwrap();
    assert_eq!(result["resources"].as_array().unwrap().len(), 1);
    assert_eq!(result["resources"][0]["content"], large);
}

#[test]
fn invalid_inventory_is_rejected_atomically_even_for_unmatched_resources() {
    let original = package(&[("视频", "first", ""), ("ppt", "second", "")]);
    for mutation in ["digest", "escape", "duplicate", "utf8", "term", "field"] {
        let mut files = original.clone();
        let mut index: Value = serde_json::from_slice(&files[INDEX]).unwrap();
        match mutation {
            "digest" => {
                files.insert("references/1.md".into(), b"changed".to_vec());
            }
            "escape" => index["resources"][1]["path"] = json!("references/../SKILL.md"),
            "duplicate" => index["resources"][1]["id"] = index["resources"][0]["id"].clone(),
            "utf8" => {
                files.insert("references/1.md".into(), vec![255]);
            }
            "term" => index["resources"][1]["terms"] = json!([""]),
            _ => index["unrecognized"] = json!(true),
        }
        files.insert(INDEX.into(), index.to_string().into_bytes());
        assert!(
            matches!(select(&files, "视频"), Err(ToolError::CorrectableInput(_))),
            "{mutation}"
        );
    }
}

#[test]
fn empty_and_excessive_queries_are_rejected() {
    let files = package(&[("视频", "video workflow", "")]);
    assert!(select(&files, " ").is_err());
    assert!(select(&files, &"字".repeat(2001)).is_err());
}

#[test]
fn semantic_margin_budget_and_dependency_gates() {
    let files = package(&[("中转", "routing", ""), ("结算", "billing", "")]);
    let mut scores = BTreeMap::from([("r0".into(), 0.83), ("r1".into(), 0.82)]);
    assert_eq!(
        rank(&files, "unknown", Some(&scores), &BTreeSet::new()).unwrap()["resources"],
        json!([])
    );
    scores.insert("r1".into(), 0.64);
    assert_eq!(
        rank(&files, "unknown", Some(&scores), &BTreeSet::new()).unwrap()["resources"][0]["id"],
        "r0"
    );
    assert_eq!(
        rank(
            &files,
            "中转",
            Some(&scores),
            &BTreeSet::from(["r0".into()])
        )
        .unwrap()["resources"],
        json!([])
    );
    let large = package(&[("中转", &"试".repeat(1501), "")]);
    assert_eq!(
        rank(&large, "中转", Some(&scores), &BTreeSet::new()).unwrap()["resources"],
        json!([])
    );
    let item = json!({"steps":[{"tool":"send"}]});
    let mut catalog = BTreeMap::new();
    assert!(!eligible(&item, &Value::Null, &catalog));
    let name = "mcp:123";
    catalog.insert(
        "send".into(),
        crate::Binding {
            raw_name: "send".into(),
            capability: name.into(),
            revision: 3,
            tool: exoharness_contracts::model::Tool {
                name: "send".into(),
                description: String::new(),
                input_schema: json!({}),
            },
        },
    );
    let mut pin = json!({"send":{"revision":3,"capability_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(name).unwrap()))}});
    assert!(eligible(&item, &pin, &catalog));
    pin["send"]["revision"] = json!(4);
    assert!(!eligible(&item, &pin, &catalog));
}
#[test]
#[ignore = "requires local BGE-Large 1024 and ONNX"]
fn real_semantic_ranking() {
    use exoharness_model_runtime::embedding::HistoryEncoder;
    use std::path::Path;
    let dir = std::env::var("EXOHARNESS_HISTORY_MODEL").unwrap();
    let lib = std::env::var("EXOHARNESS_HISTORY_ORT").unwrap();
    let encoder = HistoryEncoder::load(Path::new(&dir), Path::new(&lib)).unwrap();
    assert_eq!(encoder.dimensions, 1024);
    let files = package(&[("折线图", "chart", ""), ("配乐", "audio", "")]);
    let docs = [
        "折线图 根据各国历年国内生产总值数据绘制趋势图",
        "配乐 将上传的歌曲与视频合成并同步声音和画面",
    ]
    .map(|s| encoder.embed(s).unwrap());
    for (query, expected) in [
        ("绘制美国近几年国内生产总值的变化趋势图", Some("r0")),
        ("请把上传的歌曲和视频合成，保持音画同步", Some("r1")),
        ("讲解小学生乘法口诀", None),
    ] {
        let q = encoder.embed(query).unwrap();
        let scores = docs
            .iter()
            .enumerate()
            .map(|(i, v)| {
                (
                    format!("r{i}"),
                    v.iter().zip(&q).map(|(x, y)| x * y).sum::<f32>() as f64,
                )
            })
            .collect::<BTreeMap<_, _>>();
        eprintln!("{scores:?}");
        assert_eq!(
            rank(&files, query, Some(&scores), &BTreeSet::new()).unwrap()["resources"][0]["id"]
                .as_str(),
            expected
        );
    }
}

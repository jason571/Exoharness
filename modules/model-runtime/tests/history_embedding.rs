use exoharness_model_runtime::embedding::HistoryEncoder;
use std::{path::Path, time::Instant};
#[test]
#[ignore = "requires local BGE ONNX weights and CPU runtime"]
fn paraphrase_ranking() {
    let dir = std::env::var("EXOHARNESS_HISTORY_MODEL").unwrap();
    let runtime = std::env::var("EXOHARNESS_HISTORY_ORT").unwrap();
    let encoder = HistoryEncoder::load(Path::new(&dir), Path::new(&runtime)).unwrap();
    let cases = [
        ("外出住宿预算每晚不超过四百元", "住酒店的费用上限是多少"),
        ("报表默认以人民币计价", "之前说过财务数据的货币单位吗"),
        ("不吃花生，对坚果过敏", "帮我回顾一下饮食禁忌"),
        (
            "首选坐高铁，到站后换乘公交",
            "当时我们选的城际交通工具是什么",
        ),
        ("界面配色选择深蓝色", "页面主色用哪一种"),
        ("周三下午两点召开项目例会", "团队每周碰头的时间是什么时候"),
    ];
    let start = Instant::now();
    let corpus: Vec<_> = cases
        .iter()
        .map(|(s, _)| encoder.embed(s).unwrap())
        .collect();
    let mut hits = 0;
    for (i, (_, q)) in cases.iter().enumerate() {
        let query = encoder.embed(q).unwrap();
        let scores: Vec<_> = corpus
            .iter()
            .map(|v| v.iter().zip(&query).map(|(a, b)| a * b).sum::<f32>())
            .collect();
        let best = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        hits += usize::from(best == i);
        eprintln!("{i} best={best} similarity={:.3}", scores[i]);
    }
    eprintln!(
        "dims={} hits={hits}/6 elapsed={:?}",
        encoder.dimensions,
        start.elapsed()
    );
    let expected = std::env::var("TEST_EMBEDDING_DIMS").map_or(1024, |n| n.parse().unwrap());
    assert_eq!(encoder.dimensions, expected);
    assert!(hits >= 5);
}

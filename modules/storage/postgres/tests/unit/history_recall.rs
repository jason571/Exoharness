use super::*;
use exoharness_storage_postgres::history_recall::*;
#[test]
fn history_is_scoped_incremental_and_optional() {
    let (store, url, ns) = database();
    let mut db = sql(&url, &ns);
    store.create_session("owner", "old").unwrap();
    store.create_session("owner", "second").unwrap();
    store
        .save_memory(
            "owner",
            "p",
            true,
            &json!({"content":"compact","enabled":true}),
        )
        .unwrap();
    store
        .save_memory(
            "owner",
            "off",
            true,
            &json!({"content":"disabled","enabled":false}),
        )
        .unwrap();
    store
        .save_memory(
            "other",
            "q",
            true,
            &json!({"content":"foreign","enabled":true}),
        )
        .unwrap();
    db.batch_execute("INSERT INTO execution_turns(id,session_id,ordinal,prompt,history_content,attachments_json,capability_ids_json,status,answer,created_at,updated_at)
          SELECT 't'||i,'old',i,'request','request','[]','[]',case when i=2 then 'failed' when i=3 then 'cancelled' else 'succeeded' end,'answer',i,i FROM generate_series(1,16) i").unwrap();
    assert!(store.history_window("other", "old", 9, true, None).is_err());
    let mut w = store.history_window("owner", "old", 9, true, None).unwrap();
    assert_eq!(w.preferences, ["compact"]);
    assert!(!w.vectors);
    assert_eq!(
        w.sources.iter().map(|s| s.ordinal).collect::<Vec<_>>(),
        [1, 8]
    );
    let items = std::mem::take(&mut w.sources)
        .into_iter()
        .map(|s| Excerpt {
            standing: s.ordinal == 1,
            text: format!("item{}", s.ordinal),
            terms: vec![format!("key{}", s.ordinal)],
            source: s,
            vector: None,
        })
        .collect::<Vec<_>>();
    let hits = store
        .recall_history(&w, &items, &["key1".into()], None)
        .unwrap();
    assert_eq!(hits.matches, [(1, "item1".into())]);
    assert_eq!(hits.standing, hits.matches);
    assert_eq!(hits.digest[0].0, 8);
    let w = store
        .history_window("owner", "old", 9, false, None)
        .unwrap();
    assert!(w.preferences.is_empty());
    assert_eq!(w.sources[0].ordinal, 4);
    let second = store
        .history_window("owner", "second", 9, true, None)
        .unwrap();
    assert!(
        store
            .recall_history(&second, &[], &["key1".into()], None)
            .unwrap()
            .matches
            .is_empty()
    );
    db.batch_execute("INSERT INTO execution_external_sessions(session_id,owner_user_id,client_id,assistant_id,request_key_digest,request_digest) VALUES('second','owner','c','a','k','d')").unwrap();
    assert!(
        store
            .history_window("owner", "second", 9, true, None)
            .unwrap()
            .preferences
            .is_empty()
    );
    let mut w = store
        .history_window("owner", "old", 9, true, Some("v1"))
        .unwrap();
    if w.vectors {
        let q = vec![1f32; 1024];
        let mut items = std::mem::take(&mut w.sources)
            .into_iter()
            .map(|s| Excerpt {
                standing: false,
                text: format!("item{}", s.ordinal),
                terms: vec![],
                vector: Some(if s.ordinal == 1 {
                    q.clone()
                } else {
                    vec![-1.; 1024]
                }),
                source: s,
            })
            .collect::<Vec<_>>();
        assert!(
            store
                .recall_history(&w, &items, &[], Some(&q[..512]))
                .is_err()
        );
        let h = store.recall_history(&w, &items, &[], Some(&q)).unwrap();
        assert_eq!(h.matches, [(1, "item1".into())]);
        let revised = store
            .history_window("owner", "old", 9, true, Some("v2"))
            .unwrap();
        assert!(
            store
                .recall_history(&revised, &[], &[], Some(&q))
                .unwrap()
                .matches
                .is_empty()
        );
        items.clear();
    }
    db.batch_execute("UPDATE execution_sessions SET archived=1 WHERE id='old'")
        .unwrap();
    assert!(store.recall_history(&w, &[], &[], None).is_err());
}

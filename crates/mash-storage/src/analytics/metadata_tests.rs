use super::*;
use crate::tools::{Activity, Execution, ModelAttribution};

fn insert(db: &Connection, id: &str, ordinal: i64, parent: Option<&str>, activity: &Activity) {
    let role = if activity.tool_results.is_empty() {
        "assistant"
    } else {
        "tool"
    };
    db.execute("INSERT INTO messages(id,chat_id,ordinal,role,context_parent,content_packed,created_at,metadata)
        VALUES(?1,'chat',?2,?3,?4,silver_pack('canonical'),?5,?6)",
        rusqlite::params![id, ordinal, role, parent, ordinal * 1000, activity.encode().unwrap()]).unwrap();
}

fn call(id: &str, duration: Option<u64>) -> Activity {
    let mut value = Activity::call(Some("shell"), Some(id), None);
    value.tool_calls[0].execution =
        Execution::provider(Some("completed".into()), duration).present();
    value
}

fn result(id: &str, duration: u64) -> Activity {
    let mut value = Activity::result(Some(id), Some(false));
    value.tool_results[0].execution = Some(Execution::provider(
        Some("completed".into()),
        Some(duration),
    ));
    value
}

#[test]
fn analytics_metadata_recovers_retained_codex_measurement_and_models() {
    let (_directory, path, db) = tests::fixture();
    let mut activity = Activity::call(Some("recorded-shell"), Some("call"), None);
    activity.model = Some(ModelAttribution {
        observed: Some("observed".into()),
        requested: Some("requested".into()),
    });
    insert(&db, "call", 1, None, &activity);
    db.execute(
        "UPDATE messages SET content_packed=silver_pack(?1) WHERE id='call'",
        [r#"{"type":"commandExecution","durationMs":0,"status":"completed"}"#],
    )
    .unwrap();
    let snapshot = snapshot(&path, "node", redaction::Policy::ON).unwrap();
    let message = snapshot
        .messages
        .iter()
        .find(|message| message.id == "call")
        .unwrap();
    assert_eq!(message.model_id.as_deref(), Some("observed"));
    assert_eq!(message.requested_model_id.as_deref(), Some("requested"));
    let [tool] = snapshot.tool_calls.as_slice() else {
        panic!("one invocation expected")
    };
    assert_eq!(tool.tool_name.as_deref(), Some("recorded-shell"));
    assert_eq!(tool.tool_kind.as_deref(), Some("commandExecution"));
    assert_eq!(tool.duration_ms, Some(0));
    assert_eq!(tool.duration_message_id.as_deref(), Some("call"));
    assert_eq!(
        tool.duration_source,
        Some(crate::tools::DurationSource::Provider)
    );
    assert_eq!(tool.pairing_status, PairingStatus::CallOnly);
    assert_eq!(tool.duration_status, DurationStatus::Measured);
    assert!(
        snapshot
            .messages
            .iter()
            .find(|message| message.id == "message")
            .unwrap()
            .model_id
            .is_none()
    );
}

#[test]
fn analytics_metadata_pairs_within_branches_and_counts_each_measurement_once() {
    let (_directory, path, db) = tests::fixture();
    insert(
        &db,
        "call-a",
        1,
        Some("message"),
        &call("shared-id", Some(10)),
    );
    insert(
        &db,
        "call-b",
        2,
        Some("message"),
        &call("shared-id", Some(20)),
    );
    insert(&db, "result-a", 3, Some("call-a"), &result("shared-id", 30));
    insert(&db, "result-b", 4, Some("call-b"), &result("shared-id", 40));
    let snapshot = snapshot(&path, "node", redaction::Policy::ON).unwrap();
    assert_eq!(snapshot.tool_calls.len(), 2);
    for (row, suffix, duration) in [
        (&snapshot.tool_calls[0], "a", 30),
        (&snapshot.tool_calls[1], "b", 40),
    ] {
        assert_eq!(row.pairing_status, PairingStatus::Paired);
        assert_eq!(row.call_message_id, Some(format!("call-{suffix}")));
        assert_eq!(row.result_message_id, Some(format!("result-{suffix}")));
        assert_eq!(row.duration_message_id, row.result_message_id);
        assert_eq!(row.duration_ms, Some(duration));
        assert!(row.call_execution.as_ref().unwrap().duration_ms.is_some());
    }
}

#[test]
fn analytics_metadata_ambiguous_results_expose_no_duplicate_duration() {
    let (_directory, path, db) = tests::fixture();
    insert(&db, "call", 1, Some("message"), &call("repeated", Some(10)));
    insert(&db, "result-a", 2, Some("call"), &result("repeated", 20));
    insert(&db, "result-b", 3, Some("call"), &result("repeated", 20));
    let snapshot = snapshot(&path, "node", redaction::Policy::ON).unwrap();
    assert_eq!(snapshot.tool_calls.len(), 3);
    for row in &snapshot.tool_calls {
        assert_eq!(row.pairing_status, PairingStatus::Ambiguous);
        assert_eq!(row.duration_status, DurationStatus::Ambiguous);
        assert!(row.duration_ms.is_none());
        assert!(row.duration_source.is_none());
        assert!(row.duration_message_id.is_none());
    }
}

#[test]
fn analytics_metadata_scoped_pairs_retain_only_selected_endpoint_observations() {
    let (_directory, path, db) = tests::fixture();
    insert(&db, "call", 1, Some("message"), &call("id", Some(10)));
    insert(&db, "result", 2, Some("call"), &result("id", 20));
    let calls = snapshot_scoped(
        &path,
        "node",
        redaction::Policy::ON,
        &SnapshotScope {
            end: Some(2000),
            ..SnapshotScope::default()
        },
    )
    .unwrap();
    assert_eq!(calls.tool_calls.len(), 1);
    assert_eq!(calls.tool_calls[0].pairing_status, PairingStatus::CallOnly);
    assert_eq!(calls.tool_calls[0].duration_ms, Some(10));
    assert!(calls.tool_calls[0].result_execution.is_none());
    let results = snapshot_scoped(
        &path,
        "node",
        redaction::Policy::ON,
        &SnapshotScope {
            start: Some(2000),
            ..SnapshotScope::default()
        },
    )
    .unwrap();
    assert_eq!(results.tool_calls.len(), 1);
    assert_eq!(
        results.tool_calls[0].pairing_status,
        PairingStatus::ResultOnly
    );
    assert_eq!(results.tool_calls[0].duration_ms, Some(20));
    assert!(results.tool_calls[0].call_execution.is_none());
    assert!(results.tool_calls[0].tool_name.is_none());
    assert!(results.tool_calls[0].tool_kind.is_none());
}

#[test]
fn analytics_metadata_does_not_pair_across_siblings_or_infer_message_gap_duration() {
    let (_directory, path, db) = tests::fixture();
    insert(
        &db,
        "call",
        1,
        Some("message"),
        &Activity::call(Some("shell"), Some("id"), None),
    );
    insert(
        &db,
        "result",
        2,
        Some("message"),
        &Activity::result(Some("id"), Some(false)),
    );
    let snapshot = snapshot(&path, "node", redaction::Policy::ON).unwrap();
    assert_eq!(snapshot.tool_calls.len(), 2);
    for row in &snapshot.tool_calls {
        assert_ne!(row.pairing_status, PairingStatus::Paired);
        assert_eq!(row.duration_status, DurationStatus::Missing);
        assert!(row.duration_ms.is_none());
    }
}

#[test]
fn analytics_metadata_scope_restores_ancestor_headers_without_excluded_observations() {
    let (_directory, path, db) = tests::fixture();
    insert(&db, "call", 1, Some("message"), &call("id", Some(10)));
    insert(&db, "middle", 2, Some("call"), &call("excluded", Some(999)));
    insert(&db, "result", 3, Some("middle"), &result("id", 20));
    db.execute("UPDATE messages SET created_at=NULL,content_packed=silver_pack(CAST(zeroblob(1000000) AS TEXT)) WHERE id='middle'", []).unwrap();
    let selected = snapshot_scoped(
        &path,
        "node",
        redaction::Policy::ON,
        &SnapshotScope {
            start: Some(1000),
            end: Some(4000),
            ..SnapshotScope::default()
        },
    )
    .unwrap();
    assert_eq!(selected.messages.len(), 2);
    assert_eq!(selected.tool_calls.len(), 1);
    assert_eq!(selected.tool_calls[0].pairing_status, PairingStatus::Paired);
    assert_eq!(selected.tool_calls[0].duration_ms, Some(20));
    assert!(
        !selected
            .messages
            .iter()
            .any(|message| message.id == "middle")
    );
    assert_eq!(selected.excluded_undated_messages, 2);
}

#[test]
fn analytics_metadata_dangling_ancestry_is_ambiguous_and_cycles_fail_closed() {
    let (_directory, path, db) = tests::fixture();
    insert(&db, "call", 1, Some("message"), &call("id", Some(10)));
    insert(&db, "result", 2, Some("absent"), &result("id", 20));
    let selected = snapshot(&path, "node", redaction::Policy::ON).unwrap();
    assert_eq!(selected.tool_calls.len(), 2);
    assert!(
        selected
            .tool_calls
            .iter()
            .all(|row| row.pairing_status == PairingStatus::Ambiguous && row.duration_ms.is_none())
    );
    db.execute(
        "UPDATE messages SET context_parent='result' WHERE id='call'",
        [],
    )
    .unwrap();
    db.execute(
        "UPDATE messages SET context_parent='call' WHERE id='result'",
        [],
    )
    .unwrap();
    assert!(snapshot(&path, "node", redaction::Policy::ON).is_err());
}

#[test]
fn analytics_metadata_scoped_mixed_chat_never_treats_tree_roots_as_linear() {
    let (_directory, path, db) = tests::fixture();
    insert(&db, "call", 1, None, &call("id", None));
    insert(&db, "result", 2, None, &result("id", 20));
    insert(&db, "tree-root", 3, Some(""), &Activity::default());
    let selected = snapshot_scoped(
        &path,
        "node",
        redaction::Policy::ON,
        &SnapshotScope {
            start: Some(1000),
            end: Some(3000),
            ..SnapshotScope::default()
        },
    )
    .unwrap();
    assert_eq!(selected.tool_calls.len(), 2);
    assert!(
        selected
            .tool_calls
            .iter()
            .all(|row| row.pairing_status != PairingStatus::Paired)
    );
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]
    #[test]
    fn analytics_metadata_branch_pairing_preserves_generated_measurements(durations in proptest::collection::vec(0_u64..10000, 1..10)) {
        let mut entries = Vec::new();
        for (index, duration) in durations.iter().enumerate() {
            let root = format!("root-{index}");
            let called = format!("call-{index}");
            for (id, parent, activity) in [
                (root.clone(), String::new(), Activity::default()),
                (called.clone(), root, call("reused", Some(*duration))),
                (format!("result-{index}"), called, result("reused", *duration)),
            ] {
                entries.push(tool_rows::Entry { id, chat_id: "chat".into(), turn_id: None, ordinal: 0,
                    parent: Some(parent), activity, kind: None });
            }
        }
        entries.reverse(); // Display order does not determine ancestry.
        let rows = tool_rows::rows("source", &entries, &["chat".to_owned()].into()).unwrap();
        proptest::prop_assert_eq!(rows.len(), durations.len());
        for (index, duration) in durations.iter().enumerate() {
            let id = format!("call-{index}");
            let result_id = format!("result-{index}");
            let row = rows.iter().find(|row| row.call_message_id.as_ref() == Some(&id)).unwrap();
            proptest::prop_assert_eq!(row.result_message_id.as_deref(), Some(result_id.as_str()));
            proptest::prop_assert_eq!(row.duration_ms, Some(*duration));
            proptest::prop_assert_eq!(row.pairing_status, PairingStatus::Paired);
        }
    }
}

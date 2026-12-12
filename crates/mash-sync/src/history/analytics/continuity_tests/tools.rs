use crate::tools::{Activity, Execution};
use mash_silver::tool_activity::{self, DurationStatus, Entry, PairingStatus};

fn call(id: &str, duration: Option<u64>) -> Activity {
    let mut activity = Activity::call(Some("shell"), Some(id), None);
    activity.tool_calls[0].execution =
        Execution::provider(Some("completed".into()), duration).present();
    activity
}
fn returned(id: &str, duration: Option<u64>) -> Activity {
    let mut activity = Activity::result(Some(id), Some(false));
    activity.tool_results[0].execution =
        Execution::provider(Some("completed".into()), duration).present();
    activity
}
fn entry(id: &str, parent: Option<&str>, activity: Activity) -> Entry {
    Entry {
        id: id.into(),
        chat_id: "chat".into(),
        turn_id: None,
        ordinal: 0,
        parent: parent.map(str::to_owned),
        created_at: None,
        activity,
        kind: None,
        result_name: None,
    }
}

#[test]
fn analytical_tool_continuity_ambiguity_never_duplicates_measurements() {
    let rows = tool_activity::rows(
        "source",
        &[
            entry("root", Some(""), Activity::default()),
            entry("call", Some("root"), call("same", Some(10))),
            entry("a", Some("call"), returned("same", Some(20))),
            entry("b", Some("call"), returned("same", Some(20))),
        ],
        &["chat".into()].into(),
    )
    .unwrap();
    assert_eq!(rows.len(), 3);
    for row in rows {
        assert_eq!(row.pairing_status, PairingStatus::Ambiguous);
        assert_eq!(row.duration_status, DurationStatus::Ambiguous);
        assert!(
            row.duration_ms.is_none()
                && row.duration_source.is_none()
                && row.duration_message_id.is_none()
        );
    }
}

#[test]
fn analytical_tool_continuity_siblings_mixed_roots_and_dangling_ancestry_stay_distinct() {
    for (call_parent, result_parent, expected) in [
        (Some("root"), Some("root"), DurationStatus::Missing),
        (None, None, DurationStatus::Missing),
        (Some("root"), Some("absent"), DurationStatus::Ambiguous),
    ] {
        let rows = tool_activity::rows(
            "source",
            &[
                entry("root", Some(""), Activity::default()),
                entry("call", call_parent, call("same", None)),
                entry("result", result_parent, returned("same", None)),
            ],
            &["chat".into()].into(),
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .all(|row| row.pairing_status != PairingStatus::Paired
                    && row.duration_status == expected
                    && row.duration_ms.is_none())
        );
    }
    assert!(
        tool_activity::rows(
            "source",
            &[
                entry("call", Some("result"), call("same", Some(10))),
                entry("result", Some("call"), returned("same", Some(20))),
            ],
            &["chat".into()].into()
        )
        .is_err()
    );
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(48))]
    #[test]
    fn analytical_tool_continuity_generated_branch_measurements(
        durations in proptest::collection::vec(0_u64..10000, 1..10)
    ) {
        let mut entries = Vec::new();
        for (index, duration) in durations.iter().enumerate() {
            let root = format!("root-{index}");
            let called = format!("call-{index}");
            entries.extend([
                entry(&root, Some(""), Activity::default()),
                entry(&called, Some(&root), call("reused", Some(*duration))),
                entry(
                    &format!("result-{index}"),
                    Some(&called),
                    returned("reused", Some(*duration)),
                ),
            ]);
        }
        entries.reverse();
        let rows = tool_activity::rows("source", &entries, &["chat".into()].into()).unwrap();
        proptest::prop_assert_eq!(rows.len(), durations.len());
        for (index, duration) in durations.iter().enumerate() {
            let call_id = format!("call-{index}");
            let result_id = format!("result-{index}");
            let row = rows.iter()
                .find(|row| row.call_message_id.as_ref() == Some(&call_id))
                .unwrap();
            proptest::prop_assert_eq!(row.result_message_id.as_deref(), Some(result_id.as_str()));
            proptest::prop_assert_eq!(row.duration_ms, Some(*duration));
            proptest::prop_assert_eq!(row.pairing_status, PairingStatus::Paired);
        }
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_analytics_tool_continuity_preserves_hidden_ancestry_and_provider_zero_duration() {
    use super::super::{Selection, SourceQuery, tests::fixture};
    use crate::{
        history::tests::{chat, message},
        message_context::MessageContext,
        role::Role,
    };
    let (store, identity) = fixture().await;
    let mut root = message("root", 0, Role::User);
    root.context = MessageContext::Root;
    let mut called = message("call", 1, Role::Assistant);
    called.context = MessageContext::Parent { id: "root".into() };
    called.tools = Activity::call(Some("shell"), Some("same"), None);
    called.content = r#"{"type":"commandExecution","durationMs":0,"status":"completed"}"#.into();
    called.created_at = Some(2000);
    let mut middle = message("middle", 2, Role::Assistant);
    middle.context = MessageContext::Parent { id: "call".into() };
    middle.tools = call("excluded", Some(999));
    middle.created_at = None;
    let mut result = message("result", 3, Role::Tool);
    result.context = MessageContext::Parent {
        id: "middle".into(),
    };
    result.tools = returned("same", Some(20));
    result.created_at = Some(4000);
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[root, called, middle, result],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let allowed = [identity.node_id.clone()];
    let mut request = SourceQuery {
        selection: Some(Selection {
            start: Some(2000),
            end: Some(5000),
            ..Selection::default()
        }),
        ..SourceQuery::default()
    };
    let selected = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert_eq!(
        selected
            .messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        ["call", "result"]
    );
    assert_eq!(selected.tool_calls.len(), 1);
    assert_eq!(selected.tool_calls[0].pairing_status, PairingStatus::Paired);
    assert_eq!(selected.tool_calls[0].duration_ms, Some(20));
    request.selection.as_mut().unwrap().end = Some(3000);
    let call_only = store
        .analytics_source(&identity, &allowed, &request)
        .await
        .unwrap();
    assert_eq!(call_only.tool_calls[0].duration_ms, Some(0));
    assert_eq!(
        call_only.tool_calls[0].tool_kind.as_deref(),
        Some("commandExecution")
    );
    assert!(call_only.tool_calls[0].result_execution.is_none());
    store.retire(&identity).await.unwrap();
}

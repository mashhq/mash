use super::{DurationStatus, Entry, PairingStatus, ToolCall, rows};
use crate::tools::{Activity, DurationSource, Execution};
use std::collections::HashSet;

fn entry(id: &str, parent: Option<&str>, at: Option<i64>, activity: Activity) -> Entry {
    Entry {
        id: id.into(),
        chat_id: "chat".into(),
        turn_id: None,
        ordinal: 0,
        parent: parent.map(str::to_owned),
        created_at: at,
        activity,
        kind: None,
        result_name: None,
    }
}

fn call(id: &str) -> Activity {
    Activity::call(Some("shell"), Some(id), None)
}

fn returned(id: &str) -> Activity {
    Activity::result(Some(id), Some(false))
}

fn derive(mut entries: Vec<Entry>) -> Vec<ToolCall> {
    for (ordinal, entry) in entries.iter_mut().enumerate() {
        entry.ordinal = i64::try_from(ordinal).unwrap();
    }
    let trees: HashSet<_> = entries
        .iter()
        .filter(|entry| entry.parent.is_some())
        .map(|entry| entry.chat_id.clone())
        .collect();
    rows("", &entries, &trees).unwrap()
}

fn pair(called_at: Option<i64>, returned_at: Option<i64>) -> ToolCall {
    derive(vec![
        entry("call", None, called_at, call("a")),
        entry("result", None, returned_at, returned("a")),
    ])
    .remove(0)
}

fn unknown(row: &ToolCall) -> bool {
    row.duration_ms.is_none()
        && row.duration_source.is_none()
        && row.duration_message_id.is_none()
        && row.completed_at.is_none()
}

#[test]
fn tool_duration_is_derived_from_the_call_and_result_messages() {
    let row = pair(Some(2_000), Some(5_500));
    assert_eq!(row.pairing_status, PairingStatus::Paired);
    assert_eq!(row.duration_status, DurationStatus::Derived);
    assert_eq!(row.duration_ms, Some(3_500));
    assert_eq!(row.duration_source, Some(DurationSource::MessageBoundaries));
    assert_eq!(
        (row.started_at, row.completed_at),
        (Some(2_000), Some(5_500))
    );
    assert_eq!(row.duration_message_id.as_deref(), Some("result"));
    // The recorded observations stay as the agent left them.
    assert!(row.call_execution.is_none() && row.result_execution.is_none());
}

#[test]
fn tool_duration_stays_unknown_without_two_ordered_distinct_timestamps() {
    for (called_at, returned_at, started_at) in [
        (None, Some(5_000), None),
        (Some(2_000), None, Some(2_000)),
        (None, None, None),
        // The result precedes the call.
        (Some(5_000), Some(2_000), Some(5_000)),
        // One provider record split into two messages shares its timestamp.
        (Some(2_000), Some(2_000), Some(2_000)),
        (Some(-5), Some(2_000), None),
    ] {
        let row = pair(called_at, returned_at);
        assert_eq!(row.pairing_status, PairingStatus::Paired);
        assert_eq!(row.duration_status, DurationStatus::Missing);
        assert!(unknown(&row), "{called_at:?} {returned_at:?}");
        assert_eq!(row.started_at, started_at);
    }
}

#[test]
fn tool_duration_recorded_by_the_agent_is_never_replaced() {
    let mut measured = returned("a");
    measured.tool_results[0].execution =
        Execution::provider(Some("completed".into()), Some(40)).present();
    let row = derive(vec![
        entry("call", None, Some(2_000), call("a")),
        entry("result", None, Some(9_000), measured),
    ])
    .remove(0);
    assert_eq!(row.duration_status, DurationStatus::Measured);
    assert_eq!(row.duration_ms, Some(40));
    assert_eq!(row.duration_source, Some(DurationSource::Provider));
    // Only the start the agent left out comes from the calling message.
    assert_eq!((row.started_at, row.completed_at), (Some(2_000), None));

    // Any recorded execution time keeps the whole row as recorded, including
    // a reversed interval that has no duration.
    for (start, end, duration, status) in [
        (Some(3_000), Some(3_025), Some(25), DurationStatus::Measured),
        (Some(3_000), Some(1_000), None, DurationStatus::Missing),
        (Some(3_000), None, None, DurationStatus::Missing),
        (None, Some(3_000), None, DurationStatus::Missing),
    ] {
        let mut timed = call("a");
        timed.tool_calls[0].execution = Execution::boundaries(None, start, end).present();
        let row = derive(vec![
            entry("call", None, Some(2_000), timed),
            entry("result", None, Some(9_000), returned("a")),
        ])
        .remove(0);
        assert_eq!(row.duration_status, status);
        assert_eq!(row.duration_ms, duration);
        assert_eq!((row.started_at, row.completed_at), (start, end));
        assert_eq!(
            row.duration_source,
            duration.map(|_| DurationSource::ExecutionBoundaries)
        );
    }
}

#[test]
fn tool_duration_of_parallel_calls_runs_from_their_shared_call_message() {
    let mut calls = call("a");
    calls.tool_calls.extend(call("b").tool_calls);
    let rows = derive(vec![
        entry("root", Some(""), Some(1_000), Activity::default()),
        entry("calls", Some("root"), Some(2_000), calls),
        entry("first", Some("calls"), Some(2_300), returned("a")),
        entry("second", Some("first"), Some(7_000), returned("b")),
    ]);
    let durations: Vec<_> = rows
        .iter()
        .map(|row| {
            assert_eq!(row.duration_status, DurationStatus::Derived);
            assert_eq!(row.started_at, Some(2_000));
            (row.result_message_id.as_deref().unwrap(), row.duration_ms)
        })
        .collect();
    assert_eq!(durations, [("first", Some(300)), ("second", Some(5_000))]);

    // Results batched into one message share its timestamp.
    let mut calls = call("a");
    calls.tool_calls.extend(call("b").tool_calls);
    let mut results = returned("a");
    results.tool_results.extend(returned("b").tool_results);
    let rows = derive(vec![
        entry("calls", None, Some(2_000), calls),
        entry("results", None, Some(6_000), results),
    ]);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.duration_ms == Some(4_000)));
}

#[test]
fn tool_duration_needs_a_pair_in_two_messages() {
    let mut both = call("a");
    both.tool_results = returned("a").tool_results;
    let row = derive(vec![entry("item", None, Some(2_000), both)]).remove(0);
    assert_eq!(row.pairing_status, PairingStatus::Paired);
    assert_eq!(row.duration_status, DurationStatus::Missing);
    assert!(unknown(&row));

    let rows = derive(vec![
        entry("call", None, Some(2_000), call("a")),
        entry("stray", None, Some(3_000), returned("b")),
    ]);
    assert_eq!(rows[0].pairing_status, PairingStatus::CallOnly);
    assert_eq!(rows[0].started_at, Some(2_000));
    assert_eq!(rows[1].pairing_status, PairingStatus::ResultOnly);
    assert_eq!(rows[1].started_at, None);
    assert!(rows.iter().all(unknown));

    let rows = derive(vec![
        entry("root", Some(""), Some(1_000), Activity::default()),
        entry("call", Some("root"), Some(2_000), call("a")),
        entry("one", Some("call"), Some(3_000), returned("a")),
        entry("two", Some("call"), Some(4_000), returned("a")),
    ]);
    assert_eq!(rows.len(), 3);
    for row in &rows {
        assert_eq!(row.duration_status, DurationStatus::Ambiguous);
        assert!(unknown(row));
    }
}

#[test]
fn tool_rows_take_the_turn_of_their_nearest_member_ancestor() {
    let turn = |mut entry: Entry, turn: &str| {
        entry.turn_id = Some(turn.into());
        entry
    };
    // A tree: the second branch's call belongs to that branch's turn.
    let rows = derive(vec![
        turn(entry("prompt", Some(""), None, Activity::default()), "one"),
        entry("call", Some("prompt"), None, call("a")),
        entry("result", Some("call"), None, returned("a")),
        entry("again", Some("result"), None, call("b")),
        turn(entry("branch", Some(""), None, Activity::default()), "two"),
        entry("other", Some("branch"), None, call("c")),
        entry("rootless", Some(""), None, call("d")),
        entry("dangling", Some("absent"), None, call("e")),
        turn(entry("member", Some("prompt"), None, call("f")), "three"),
    ]);
    let turns: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                row.call_message_id.as_deref().unwrap(),
                row.turn_id.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        turns,
        [
            ("again", Some("one")),
            ("call", Some("one")),
            ("dangling", None),
            ("member", Some("three")),
            ("other", Some("two")),
            ("rootless", None),
        ]
    );
    // A linear chat follows the previous message; nothing precedes the first.
    let rows = derive(vec![
        entry("early", None, None, call("a")),
        turn(entry("prompt", None, None, Activity::default()), "one"),
        entry("call", None, None, call("b")),
        entry("stray", None, None, returned("z")),
    ]);
    let turns: Vec<_> = rows.iter().map(|row| row.turn_id.as_deref()).collect();
    assert_eq!(turns, [Some("one"), None, Some("one")]);
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(96))]
    #[test]
    fn tool_duration_generated_pairs_match_an_independent_expectation(
        pairs in proptest::collection::vec(
            (
                proptest::option::of(-10_i64..10_000),
                proptest::option::of(-10_i64..10_000),
                proptest::option::of(0_u64..500),
                proptest::bool::ANY,
            ),
            1..12,
        )
    ) {
        let mut entries = Vec::new();
        for (index, (called_at, returned_at, recorded, answered)) in pairs.iter().enumerate() {
            let id = format!("id-{index}");
            entries.push(entry(&format!("call-{index}"), None, *called_at, call(&id)));
            if *answered {
                let mut result = returned(&id);
                result.tool_results[0].execution = Execution::provider(None, *recorded).present();
                entries.push(entry(&format!("result-{index}"), None, *returned_at, result));
            }
        }
        let rows = derive(entries);
        proptest::prop_assert_eq!(rows.len(), pairs.len());
        for (index, (called_at, returned_at, recorded, answered)) in pairs.iter().enumerate() {
            let name = format!("call-{index}");
            let row = rows.iter().find(|row| row.call_message_id.as_ref() == Some(&name)).unwrap();
            let start = called_at.filter(|time| *time >= 0);
            let gap = start.zip(*returned_at).map(|(start, end)| end - start).filter(|gap| *gap > 0);
            let (duration, status, source) = match (answered, recorded, gap) {
                (true, Some(recorded), _) =>
                    (Some(*recorded), DurationStatus::Measured, Some(DurationSource::Provider)),
                (true, None, Some(gap)) => (
                    Some(u64::try_from(gap).unwrap()),
                    DurationStatus::Derived,
                    Some(DurationSource::MessageBoundaries),
                ),
                _ => (None, DurationStatus::Missing, None),
            };
            proptest::prop_assert_eq!(row.duration_ms, duration);
            proptest::prop_assert_eq!(row.duration_status, status);
            proptest::prop_assert_eq!(row.duration_source, source);
            proptest::prop_assert_eq!(row.started_at, start);
            proptest::prop_assert_eq!(
                row.completed_at,
                returned_at.filter(|_| status == DurationStatus::Derived)
            );
        }
    }
}

#[test]
fn a_result_only_row_takes_the_name_its_provider_records_on_the_result() {
    let mut output = entry("result", None, None, returned("a"));
    output.result_name = Some("list_artifacts".into());
    let rows = derive(vec![output, entry("other", None, None, returned("b"))]);
    let observed = rows
        .iter()
        .map(|row| (row.pairing_status, row.tool_name.as_deref()))
        .collect::<Vec<_>>();
    assert_eq!(
        observed,
        [
            (PairingStatus::ResultOnly, None),
            (PairingStatus::ResultOnly, Some("list_artifacts")),
        ]
    );
    // A call's own name decides a paired row.
    let mut result = entry("result", None, None, returned("a"));
    result.result_name = Some("other".into());
    let paired = derive(vec![entry("call", None, None, call("a")), result]).remove(0);
    assert_eq!(paired.tool_name.as_deref(), Some("shell"));
}

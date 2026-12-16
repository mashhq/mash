use super::super::{Scalar, tests::fixture};
use super::postgres_tests::{number, request, run};
use crate::{history::HistoryStore, shared::server::Identity};
use serde_json::json;

async fn timestamps(store: &HistoryStore, identity: &Identity, times: &[Option<i64>]) {
    let mut chat = store.chat(identity, "chat").await.unwrap().unwrap();
    chat.created_at = times.iter().flatten().min().copied();
    chat.updated_at = times.iter().flatten().max().copied();
    let template = store
        .chat_messages(identity, "chat")
        .await
        .unwrap()
        .remove(0);
    let messages = times
        .iter()
        .enumerate()
        .map(|(index, time)| {
            let mut message = template.clone();
            message.id = format!("event-{index}");
            message.ordinal = i64::try_from(index).unwrap();
            message.created_at = *time;
            message
        })
        .collect::<Vec<_>>();
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_sessions_boundaries_types_and_empty_windows() {
    let (store, identity) = fixture().await;
    timestamps(
        &store,
        &identity,
        &[
            Some(0),
            Some(1_800_000),
            Some(1_800_000),
            Some(3_600_001),
            None,
        ],
    )
    .await;
    let mut detail = request(json!({
        "version":1,"grain":"sessions","select":["session_number","elapsed_minutes","message_count"],
        "order_by":[{"field":"session_number"}]
    }));
    let result = run(&store, &identity, &detail).await;
    assert_eq!(result.columns[1].kind, "FLOAT8");
    assert_eq!(
        result.rows,
        vec![
            vec![Scalar::Integer(1), Scalar::Number(30.0), Scalar::Integer(3)],
            vec![Scalar::Integer(2), Scalar::Number(0.0), Scalar::Integer(1)]
        ]
    );
    let histogram = request(json!({
        "version":1,"measures":[{"name":"sessions"}],
        "group_by":[{"kind":"duration","field":"elapsed_minutes","boundaries":[0,5,30,60,240],"alias":"bin"}],
        "order_by":[{"field":"bin_start"}]
    }));
    let result = run(&store, &identity, &histogram).await;
    assert_eq!(result.columns[0].kind, "INT4");
    assert_eq!(result.columns[1].kind, "INT4");
    assert_eq!(
        result.rows,
        vec![
            vec![Scalar::Integer(0), Scalar::Integer(5), Scalar::Integer(1)],
            vec![Scalar::Integer(30), Scalar::Integer(60), Scalar::Integer(1)]
        ]
    );
    detail.selection = Some(super::super::QueryScope {
        start: Some(0),
        end: Some(1_800_000),
        ..Default::default()
    });
    // A stored session belongs to the window its start falls in, whole.
    let whole = run(&store, &identity, &detail).await;
    assert_eq!(
        whole.rows,
        vec![vec![
            Scalar::Integer(1),
            Scalar::Number(30.0),
            Scalar::Integer(3)
        ]]
    );
    assert_eq!(whole.provenance.excluded_undated_messages, 1);
    // Another idle time sessionizes the selected messages only, clipped.
    detail.session = Some(super::Session {
        idle_minutes: 30.000_000_1,
    });
    let clipped = run(&store, &identity, &detail).await;
    assert_eq!(
        clipped.rows,
        vec![vec![
            Scalar::Integer(1),
            Scalar::Number(0.0),
            Scalar::Integer(1)
        ]]
    );
    detail.session = None;
    detail.selection.as_mut().unwrap().start = Some(1);
    assert_eq!(
        run(&store, &identity, &detail).await.rows,
        Vec::<Vec<Scalar>>::new()
    );
    timestamps(&store, &identity, &[Some(0), Some(115), Some(231)]).await;
    detail.selection = None;
    detail.session = Some(super::Session {
        idle_minutes: 0.001_916_666_666_666_666_6,
    });
    let fractional = run(&store, &identity, &detail).await;
    assert_eq!(fractional.rows.len(), 2);
    assert_eq!(fractional.rows[0][2], Scalar::Integer(2));
    assert!((number(&fractional.rows[0][1]) - 0.001_916_666_666_666_666_6).abs() < 1e-18);
    assert_eq!(fractional.rows[1][2], Scalar::Integer(1));
    let overflow_events = (0..=12)
        .map(|event| Some(event * 20 * 60_000))
        .collect::<Vec<_>>();
    timestamps(&store, &identity, &overflow_events).await;
    assert_eq!(
        run(&store, &identity, &histogram).await.rows,
        vec![vec![Scalar::Integer(240), Scalar::Null, Scalar::Integer(1)]]
    );
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_builder_explicit_timezone_buckets_across_dst() {
    let (store, identity) = fixture().await;
    let times = [
        "2026-03-28T23:30:00Z",
        "2026-03-29T00:30:00Z",
        "2026-03-29T01:30:00Z",
        "2026-10-25T00:30:00Z",
        "2026-10-25T01:30:00Z",
    ]
    .map(|value| Some(value.parse::<jiff::Timestamp>().unwrap().as_millisecond()));
    timestamps(&store, &identity, &times).await;
    for (bucket, zone, expected) in [
        (
            "day",
            "UTC",
            vec![("2026-03-28", 1), ("2026-03-29", 2), ("2026-10-25", 2)],
        ),
        (
            "day",
            "Europe/Berlin",
            vec![("2026-03-29", 3), ("2026-10-25", 2)],
        ),
        (
            "week",
            "Europe/Berlin",
            vec![("2026-03-23", 3), ("2026-10-19", 2)],
        ),
        (
            "month",
            "Europe/Berlin",
            vec![("2026-03-01", 3), ("2026-10-01", 2)],
        ),
    ] {
        let result = run(&store, &identity, &request(json!({
            "version":1,"measures":[{"name":"prompts"}],
            "group_by":[{"kind":"time","field":"created_at","bucket":bucket,"timezone":zone,"alias":"day"}],
            "order_by":[{"field":"day"}]
        }))).await;
        assert_eq!(
            result.rows,
            expected
                .into_iter()
                .map(|(day, count)| vec![Scalar::Text(day.into()), Scalar::Integer(count)])
                .collect::<Vec<_>>()
        );
    }
    store.retire(&identity).await.unwrap();
}

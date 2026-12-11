//! The records a period's reflection says agents leaned on: the ones asked
//! for most inside the period, counted from the usage log.
use super::{Read, save};
use crate::history::analytics::{
    Query, REFLECTION_MEMORY_READS, Scalar,
    memory_tests::{store, text},
    tests::query,
};

fn over(from: &str, to: &str) -> Query {
    let mut request = query(REFLECTION_MEMORY_READS);
    request.parameters = [("from", from), ("to", to)]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), Scalar::Text(value.to_owned())))
        .collect();
    request
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_reflection_reads_count_what_agents_asked_for_in_the_period() {
    let (store, identity) = store().await;
    let group = identity.group_id.as_str();
    let most = save(&store, &identity, "Most", "message-0").await.record_id;
    let once = save(&store, &identity, "Once", "message-1").await.record_id;
    let shown = save(&store, &identity, "Shown", "message-2")
        .await
        .record_id;
    let here = "analytics";
    for event in [
        Read::asked("recall_records", 1_000).naming(here, &most),
        Read::asked("get_record", 2_000)
            .by(Some("mcp"), Some("codex-mcp-client"))
            .naming(here, &most),
        Read::asked("list_records", 3_000)
            .naming(here, &most)
            .naming(here, &once),
        // Not asked: the hook's showing and the dashboard's own list.
        Read::injected(4_000).naming(here, &shown),
        Read::asked("list_records", 5_000)
            .by(Some("dashboard"), None)
            .naming(here, &shown),
        // Asked, but a day after the period.
        Read::asked("get_record", 90_000_000).naming(here, &once),
    ] {
        event.seed(&store, group).await;
    }
    let nodes = [identity.node_id.clone()];
    let day = over("1970-01-01T00:00:00Z", "1970-01-02T00:00:00Z");
    let rows = store.analyze(&identity, &nodes, &day).await.unwrap().rows;
    // Most asked first; a record only shown or read by the dashboard is absent.
    let asked: Vec<_> = rows
        .iter()
        .map(|row| (row[2].clone(), row[15].clone(), row[16].clone()))
        .collect();
    assert_eq!(
        asked,
        [
            (
                text(&most),
                Scalar::Integer(3),
                text("claude-code\ncodex-mcp-client")
            ),
            (text(&once), Scalar::Integer(1), text("claude-code")),
        ]
    );
    // Each is read as the period's records are: its words and one message.
    assert_eq!(rows[0][4..7], ["note", "Most", "active"].map(text));
    assert_eq!(rows[0][13], text("message-0"));
    let next = over("1970-01-02T00:00:00Z", "1970-01-03T00:00:00Z");
    let later = store.analyze(&identity, &nodes, &next).await.unwrap().rows;
    assert_eq!(later.len(), 1);
    assert_eq!(later[0][2], text(&once));
    store.retire(&identity).await.unwrap();
}

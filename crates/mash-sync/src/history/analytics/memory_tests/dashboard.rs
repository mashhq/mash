//! The queries the dashboard's Insights Memory tab runs
//! (`dashboard/src/lib/memory/*.sql`): each is an ordinary checked query the
//! restricted reader can run, with the columns the page reads.
use super::store;
use crate::history::analytics::{sql, tests::query};

const QUERIES: [(&str, &str, &[&str]); 4] = [
    (
        "records",
        include_str!("../../../../../../dashboard/src/lib/memory/records.sql"),
        &[
            "source_id",
            "node_id",
            "record_id",
            "kind",
            "statement",
            "scope_kind",
            "project",
            "state",
            "review",
            "saved_at",
            "recorded_at",
            "project_key",
            "project_name",
        ],
    ),
    (
        "reads",
        include_str!("../../../../../../dashboard/src/lib/memory/reads.sql"),
        &[
            "source_id",
            "record_id",
            "agent",
            "asked",
            "shown",
            "last_asked_at",
        ],
    ),
    (
        "confirmations",
        include_str!("../../../../../../dashboard/src/lib/memory/confirmations.sql"),
        &["source_id", "record_id", "confirmed_at"],
    ),
    (
        "misses",
        include_str!("../../../../../../dashboard/src/lib/memory/misses.sql"),
        &[
            "read_at",
            "tool",
            "asked",
            "scope_kind",
            "project",
            "agent",
            "chat_id",
            "node_id",
            "project_key",
            "project_name",
        ],
    ),
];

#[test]
fn dashboard_memory_queries_are_ordinary_checked_queries() {
    for (name, text, _) in QUERIES {
        let checked = sql::check(text, &[]).unwrap_or_else(|error| panic!("{name}: {error:?}"));
        assert!(!checked.uses_tool_calls, "{name}");
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_dashboard_memory_queries_run_with_the_columns_the_page_reads() {
    let (store, identity) = store().await;
    let nodes = [identity.node_id.clone()];
    for (name, text, columns) in QUERIES {
        let result = store
            .analyze(&identity, &nodes, &query(text))
            .await
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
        let named: Vec<&str> = result
            .columns
            .iter()
            .map(|column| column.name.as_str())
            .collect();
        assert_eq!(named, columns, "{name}");
    }
    store.retire(&identity).await.unwrap();
}

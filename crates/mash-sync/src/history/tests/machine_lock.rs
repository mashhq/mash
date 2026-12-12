//! The machine lock serializes the writers of one machine, and leaves a
//! foreign-key check, such as a usage event's insert, free to proceed while
//! a long write holds it.
use crate::history::{
    HistoryStore,
    usage::{Event, Operation, Outcome},
};
use crate::shared::server::Identity;
use std::time::Duration;

async fn machine() -> (HistoryStore, Identity) {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "locked".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    (store, identity)
}

async fn remove(store: &HistoryStore, identity: &Identity) {
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

/// Lock the machine's row with `query` without waiting, on a connection and
/// transaction of its own; the SQLSTATE when another transaction's lock
/// conflicts.
async fn try_lock(
    store: &HistoryStore,
    identity: &Identity,
    query: &'static str,
) -> Option<String> {
    let mut transaction = store.pool.begin().await.unwrap();
    let result = sqlx::query(query)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&mut *transaction)
        .await;
    transaction.rollback().await.unwrap();
    result.err().map(|error| {
        error
            .as_database_error()
            .and_then(sqlx::error::DatabaseError::code)
            .unwrap()
            .into_owned()
    })
}

/// A writer holding the lock, as ingestion does: it has also changed the
/// row's other columns.
async fn writing<'a>(
    store: &'a HistoryStore,
    identity: &Identity,
) -> sqlx::Transaction<'a, sqlx::Postgres> {
    let mut transaction = store.write(identity).await.unwrap();
    sqlx::query("UPDATE mash.machines SET ingestion_sequence=ingestion_sequence+1 WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&mut *transaction)
        .await
        .unwrap();
    transaction
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_writers_of_one_machine_wait_for_each_other() {
    let (store, identity) = machine().await;
    let held = writing(&store, &identity).await;
    // Every lock a writer or a retirement takes conflicts with it; only a
    // foreign-key check's does not.
    for (query, expected) in [
        (
            "SELECT 1 FROM mash.machines WHERE group_id=$1 AND node_id=$2 FOR NO KEY UPDATE NOWAIT",
            Some("55P03"),
        ),
        (
            "SELECT 1 FROM mash.machines WHERE group_id=$1 AND node_id=$2 FOR UPDATE NOWAIT",
            Some("55P03"),
        ),
        (
            "SELECT 1 FROM mash.machines WHERE group_id=$1 AND node_id=$2 FOR SHARE NOWAIT",
            Some("55P03"),
        ),
        (
            "SELECT 1 FROM mash.machines WHERE group_id=$1 AND node_id=$2 FOR KEY SHARE NOWAIT",
            None,
        ),
    ] {
        assert_eq!(
            try_lock(&store, &identity, query).await.as_deref(),
            expected,
            "{query}"
        );
    }
    // A second writer waits for the first to commit, then proceeds.
    let second = store.write(&identity);
    tokio::pin!(second);
    assert!(
        tokio::time::timeout(Duration::from_millis(500), second.as_mut())
            .await
            .is_err(),
        "a second writer of the machine did not wait"
    );
    held.commit().await.unwrap();
    let second = tokio::time::timeout(Duration::from_secs(30), second)
        .await
        .unwrap()
        .unwrap();
    second.rollback().await.unwrap();
    remove(&store, &identity).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_usage_event_is_kept_while_its_machine_is_written() {
    let (store, identity) = machine().await;
    let held = writing(&store, &identity).await;
    let event = Event {
        group_id: identity.group_id.clone(),
        node_id: identity.node_id.clone(),
        at_ms: 1000,
        operation: Operation::ListChats,
        caller: None,
        client: None,
        client_version: None,
        mash_version: None,
        caller_session: None,
        call_id: None,
        query: None,
        parameters: serde_json::json!({}),
        outcome: Outcome::Ok,
        error_kind: None,
        result_count: Some(0),
        results: Vec::new(),
        latency_ms: 1,
    };
    // Its insert's foreign-key check on the machine row does not wait for
    // the writer, which for a large chat can hold the lock for minutes.
    let kept = tokio::time::timeout(Duration::from_secs(10), store.record_usage(&[event]))
        .await
        .expect("a usage event waited for its machine's writer")
        .unwrap();
    assert_eq!(kept, 1);
    held.commit().await.unwrap();
    remove(&store, &identity).await;
}

//! A source commit reads and writes its whole chat by difference, and a forget or a retirement
//! deletes it, so their statements run under the bulk limit, not the pool's
//! 30 seconds that stopped a large chat's rewrite on every attempt while the
//! disk was busy.
use super::tests::{begin, message, start, upload};
use super::{HistoryStore, Identity};
use crate::history::tests::limits;
use crate::message_context::MessageContext;
use mash_ingest::ingestion::Command;

const NODE: &str = "statement-limit";

async fn commit(store: &HistoryStore, identity: &Identity, sequence: &mut u64, scan: &str) {
    let attempt = format!("{scan}-attempt");
    let mut row = message("rewritten");
    row.context = MessageContext::Linear;
    let commands = [
        start(scan),
        begin(scan, &attempt),
        Command::AppendMessages {
            attempt: attempt.clone(),
            offset: 0,
            messages: vec![row],
        },
        Command::CommitSource {
            attempt,
            messages: 1,
        },
    ];
    for command in commands {
        *sequence += 1;
        let receipt = store
            .ingest(identity, &upload(*sequence, command))
            .await
            .unwrap();
        assert_eq!(receipt.outcome, mash_ingest::ingestion::Outcome::Applied);
    }
}

/// A store with one admitted machine of a new group, whose chat writes and
/// deletes are watched, holding the chat `commit` writes.
async fn committed() -> (HistoryStore, Identity, u64) {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: NODE.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    limits::watch(&store, &identity.group_id).await;
    let mut sequence = 0;
    commit(&store, &identity, &mut sequence, "first").await;
    (store, identity, sequence)
}

async fn deletes(store: &HistoryStore, identity: &Identity) -> Vec<(String, String)> {
    limits::limits(store, &identity.group_id, NODE, "DELETE").await
}

async fn remove(store: &HistoryStore, identity: &Identity) {
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_ingestion_rewrites_a_chat_under_the_bulk_statement_limit() {
    let (store, identity, mut sequence) = committed().await;
    // Committing the source again writes the stored chat by difference,
    // reading all of it, from its row on.
    commit(&store, &identity, &mut sequence, "second").await;
    assert_eq!(
        limits::limits(&store, &identity.group_id, NODE, "INSERT").await,
        limits::bulk()
    );
    remove(&store, &identity).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_forget_deletes_a_chat_under_the_bulk_statement_limit() {
    let (store, identity, _) = committed().await;
    let forgotten = store.forget(&identity, "chat").await.unwrap();
    assert!(forgotten.forgotten);
    assert_eq!(deletes(&store, &identity).await, limits::bulk());
    remove(&store, &identity).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_retirement_deletes_history_under_the_bulk_statement_limit() {
    let (store, identity, _) = committed().await;
    // Deleting the machine's row cascades through its chats.
    store.retire(&identity).await.unwrap();
    assert_eq!(deletes(&store, &identity).await, limits::bulk());
    remove(&store, &identity).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_bulk_limit_ends_with_its_transaction() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let mut connection = store.pool.acquire().await.unwrap();
    let settings = "SELECT current_setting('statement_timeout'),current_setting('lock_timeout')";
    let mut transaction = sqlx::Connection::begin(&mut *connection).await.unwrap();
    crate::history::bulk_limits(&mut transaction).await.unwrap();
    let inside: (String, String) = sqlx::query_as(settings)
        .fetch_one(&mut *transaction)
        .await
        .unwrap();
    assert_eq!(inside, ("10min".to_owned(), "30s".to_owned()));
    transaction.commit().await.unwrap();
    let after: (String, String) = sqlx::query_as(settings)
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    assert_eq!(after, ("30s".to_owned(), "0".to_owned()));
}

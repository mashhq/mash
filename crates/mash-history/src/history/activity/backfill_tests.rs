//! The background derivation of a large chat never holds back ingestion on
//! the same machine, and ends with the rows a write would have made, also
//! when the chat changes or is forgotten while it is being derived.
use crate::history::{
    HistoryStore, replace_chat,
    tests::{chat, message},
    writing::tests::{assert_derived, snapshot},
};
use crate::{role::Role, shared::server::Identity, tools::Activity};
use std::time::{Duration, Instant};

const MESSAGES: i64 = 8_000;

fn messages(chat: &str, count: i64) -> Vec<crate::shared::protocol::MessageRecord> {
    (0..count)
        .map(|ordinal| {
            let mut message = message(
                &format!("{chat}-m{ordinal}"),
                ordinal,
                match ordinal % 3 {
                    0 => Role::User,
                    1 => Role::Assistant,
                    _ => Role::Tool,
                },
            );
            // Seconds apart, with a long pause now and then.
            message.created_at = Some(1_000 + ordinal * 1_000 + (ordinal / 500) * 3_600_000);
            match ordinal % 3 {
                1 => {
                    message.tools = Activity::call(
                        Some("Bash"),
                        Some(&format!("{chat}-c{ordinal}")),
                        Some(&serde_json::json!({"command": "cd /w && cargo test"})),
                    );
                }
                2 => {
                    message.tools =
                        Activity::result(Some(&format!("{chat}-c{}", ordinal - 1)), None);
                    message.projection.clear();
                }
                _ => {}
            }
            message
        })
        .collect()
}

async fn write(store: &HistoryStore, identity: &Identity, id: &str, count: i64) -> Duration {
    let mut record = chat();
    record.id = id.into();
    let mut rows = messages(id, count);
    for row in &mut rows {
        row.chat_id = id.into();
    }
    let started = Instant::now();
    let mut transaction = store.write(identity).await.unwrap();
    replace_chat(&mut transaction, identity, &record, &rows)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    started.elapsed()
}

/// Mark the machine's chats as derived by no rule, as after the upgrade
/// that added the rules, with their rows gone.
async fn undo(store: &HistoryStore, identity: &Identity) {
    for statement in [
        "DELETE FROM mash.chat_sessions WHERE group_id=$1",
        "DELETE FROM mash.chat_activity_spans WHERE group_id=$1",
        "UPDATE mash.tool_activity SET program=NULL,program_status=NULL,digest=NULL WHERE group_id=$1",
        "UPDATE mash.chats SET sessions_version=0,spans_version=0,programs_version=0 WHERE group_id=$1",
    ] {
        sqlx::query(statement)
            .bind(&identity.group_id)
            .execute(&store.pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_backfill_of_a_large_chat_lets_ingestion_commit_and_matches_a_write() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "backfill");
    store.admit(&identity).await.unwrap();
    // Writing the large chat holds the lock about as long as deriving it
    // whole would: seconds, where each commit below waits far less.
    write(&store, &identity, "large", MESSAGES).await;
    write(&store, &identity, "small", 30).await;
    undo(&store, &identity).await;

    // Ingestion keeps committing for the same machine while the backfill
    // works; each commit takes its lock and finishes well within its limit.
    let backfill = {
        let store = store.clone();
        tokio::spawn(async move { store.backfill_activity().await })
    };
    let mut slowest = Duration::ZERO;
    let mut commits = 0;
    while !backfill.is_finished() || commits < 3 {
        let id = format!("ingested-{commits}");
        slowest = slowest.max(write(&store, &identity, &id, 40).await);
        commits += 1;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(backfill.await.unwrap().unwrap() >= 2);
    assert!(slowest < Duration::from_secs(5), "{slowest:?}");
    // Every chat reads as a write made it: deriving it again changes nothing.
    assert_derived(&store, &identity).await;
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_backfill_leaves_a_chat_written_or_forgotten_meanwhile_to_that_write() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "backfill");
    store.admit(&identity).await.unwrap();
    write(&store, &identity, "large", MESSAGES).await;
    write(&store, &identity, "gone", 600).await;
    undo(&store, &identity).await;
    let backfill = {
        let store = store.clone();
        tokio::spawn(async move { store.backfill_activity().await })
    };
    // Grow one chat and forget the other while they are being derived.
    write(&store, &identity, "large", MESSAGES + 7).await;
    store.forget(&identity, "gone").await.unwrap();
    backfill.await.unwrap().unwrap();
    let after = snapshot(&store, &identity).await;
    // Deriving the stored chat again changes nothing: it is current.
    assert_derived(&store, &identity).await;
    assert_eq!(snapshot(&store, &identity).await, after);
    let versions: Vec<(String, i32)> =
        sqlx::query_as("SELECT id,sessions_version FROM mash.chats WHERE group_id=$1 ORDER BY id")
            .bind(&identity.group_id)
            .fetch_all(&store.pool)
            .await
            .unwrap();
    assert_eq!(
        versions,
        vec![("large".to_owned(), super::SESSIONS_VERSION)]
    );
    store.retire(&identity).await.unwrap();
}

//! What derived writes wait for: a keep of a chat's annotation, chapter
//! note or correction locks that chat's row alone, so it completes while a
//! large source of the same machine is being committed; and a chapter of a
//! very large chat is read by its ordinals, not the whole chat.
use super::tests::{facts, kept};
use super::*;
use crate::history::{
    replace_chat,
    tests::{chat, message},
};
use crate::role::Role;
use std::time::{Duration, Instant};

async fn store() -> (HistoryStore, Identity) {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let store = HistoryStore::open(&url).await.unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "locked");
    store.admit(&identity).await.unwrap();
    (store, identity)
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn postgres_a_keep_completes_while_the_machine_commits_a_large_source() {
    let (store, identity) = store().await;
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[
            message("ask", 0, Role::User),
            message("reply", 1, Role::Assistant),
        ],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    let fingerprint: String =
        sqlx::query_scalar("SELECT fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    // Another connection holds the machine's lock, as ingestion does for
    // the whole commit of a large source, and keeps holding it.
    let ingestion = store.write(&identity).await.unwrap();
    let began = Instant::now();
    let facts = facts();
    let keep = tokio::time::timeout(
        Duration::from_secs(10),
        store.keep_annotation(&identity, kept(&fingerprint, Ok(&facts))),
    )
    .await
    .expect("the keep waited for the machine's lock")
    .unwrap();
    assert!(keep);
    assert!(began.elapsed() < Duration::from_secs(10));
    drop(ingestion);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL; prints how long a chapter's read takes"]
async fn postgres_a_chapter_of_a_twelve_thousand_message_chat_is_read_by_its_ordinals() {
    let (store, identity) = store().await;
    let text = "a line of ordinary dialogue about the fixture work ".repeat(20);
    let messages: Vec<_> = (0..12_000)
        .map(|ordinal| {
            let role = if ordinal % 2 == 0 {
                Role::User
            } else {
                Role::Assistant
            };
            let mut message = message(&format!("m{ordinal}"), ordinal, role);
            message.projection = text.clone();
            message.content = text.clone();
            message
        })
        .collect();
    let mut transaction = store.write_bulk(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat(), &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    // As autovacuum would after a bulk write; the read is timed below.
    sqlx::query("ANALYZE mash.messages, mash.message_payloads")
        .execute(&store.pool)
        .await
        .unwrap();
    let began = Instant::now();
    let (_, lines) = store
        .chapter_lines(&identity, "chat", 6_000, 6_199)
        .await
        .unwrap()
        .unwrap();
    let chapter = began.elapsed();
    let began = Instant::now();
    let span = store.chat_span(&identity, "chat").await.unwrap().unwrap();
    let whole = began.elapsed();
    eprintln!(
        "a 200-message chapter of a 12,000-message chat read in {chapter:?}; its span in {whole:?}"
    );
    assert_eq!(lines.len(), 200);
    assert_eq!((span.1, span.2, span.3), (0, 11_999, 12_000));
    assert!(chapter < Duration::from_secs(5), "{chapter:?}");
    // The tests share one database, and each analytical memory read checks
    // evidence against every message in it (mash-xwq4): twelve thousand
    // left behind made a misplanned read in a later test take over 10 s.
    store.retire(&identity).await.unwrap();
}

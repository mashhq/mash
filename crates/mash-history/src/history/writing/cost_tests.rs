//! A long chat that grows by a few messages is written by difference: only
//! the new messages and what derives from them are written (GitHub #351).
use crate::history::{HistoryStore, replace_chat, token};
use crate::{role::Role, shared::server::Identity, tools::Activity};

const MESSAGES: i64 = 5_000;

fn messages(count: i64) -> Vec<crate::shared::protocol::MessageRecord> {
    (0..count)
        .map(|ordinal| {
            let id = format!("m{ordinal}");
            let mut message = crate::history::tests::message(
                &id,
                ordinal,
                match ordinal % 4 {
                    0 => Role::User,
                    3 => Role::Tool,
                    _ => Role::Assistant,
                },
            );
            match ordinal % 4 {
                2 => {
                    message.tools =
                        Activity::call(Some(&format!("c{ordinal}")), Some("shell"), None);
                }
                3 => {
                    message.tools = Activity::result(Some(&format!("c{}", ordinal - 1)), None);
                    message.projection = String::new();
                }
                _ => {
                    message.content = format!(
                        "edited crates/app/src/file{}.rs {}",
                        ordinal % 7,
                        "words ".repeat(40)
                    );
                }
            }
            message
        })
        .collect()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_failed_fresh_batch_leaves_no_partial_chat_after_rollback() {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "batch".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let chat = crate::history::tests::chat();
    let count = super::message::MAX_ROWS + 2;
    let last_ordinal = i64::try_from(count - 1).unwrap();
    let mut records = messages(last_ordinal + 1);
    records.last_mut().unwrap().ordinal = -1;

    let mut transaction = store.write(&identity).await.unwrap();
    let error = replace_chat(&mut transaction, &identity, &chat, &records)
        .await
        .unwrap_err();
    assert!(
        error
            .error
            .message
            .contains("invalid message identity or ordinal")
    );
    let earlier_inserts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(&chat.id)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();
    assert!(earlier_inserts > 0);
    transaction.rollback().await.unwrap();
    assert!(store.chats(&identity).await.unwrap().is_empty());

    let mut retry = store.write(&identity).await.unwrap();
    records.last_mut().unwrap().ordinal = last_ordinal;
    let written = replace_chat(&mut retry, &identity, &chat, &records)
        .await
        .unwrap();
    assert_eq!(written.inserted, u64::try_from(count).unwrap());
    retry.commit().await.unwrap();
    assert_eq!(
        store
            .chat_messages(&identity, &chat.id)
            .await
            .unwrap()
            .len(),
        count
    );
    store.retire(&identity).await.unwrap();
}

/// Rows of the chat and of everything derived from it that the transaction
/// `xid` wrote.
async fn written_by(store: &HistoryStore, identity: &Identity, xid: &str) -> i64 {
    let mut total = 0;
    for table in [
        "messages",
        "message_analytics",
        "turns",
        "tool_activity",
        "chat_references",
    ] {
        let count: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM mash.{table} WHERE group_id=$1 AND node_id=$2 AND xmin::text=$3"
        )))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(xid)
        .fetch_one(&store.pool)
        .await
        .unwrap();
        total += count;
    }
    let payloads: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.message_payloads WHERE group_id=$1 AND node_id=$2 AND xmin::text=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(xid)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    total + payloads
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_long_chat_grown_by_three_messages_writes_only_them() {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "long".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let chat = crate::history::tests::chat();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat, &messages(MESSAGES))
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    // As autovacuum would have done for a chat stored earlier.
    sqlx::query("ANALYZE").execute(&store.pool).await.unwrap();

    let started = std::time::Instant::now();
    let mut transaction = store.write(&identity).await.unwrap();
    let xid: String = sqlx::query_scalar("SELECT xid(pg_current_xact_id())::text")
        .fetch_one(&mut *transaction)
        .await
        .unwrap();
    let written = replace_chat(&mut transaction, &identity, &chat, &messages(MESSAGES + 3))
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let elapsed = started.elapsed();
    assert_eq!(
        written,
        crate::history::Written {
            inserted: 3,
            kept: u64::try_from(MESSAGES).unwrap(),
            ..Default::default()
        }
    );
    // Three messages and their payloads and projections, the turn they
    // join and its members' turn, and their tool row: nothing else.
    let rows = written_by(&store, &identity, &xid).await;
    eprintln!("{MESSAGES} messages, 3 appended: {rows} rows written in {elapsed:?}");
    assert!((9..=40).contains(&rows), "{rows}");
    store.retire(&identity).await.unwrap();
}

/// Rows written before what they were written from was recorded are
/// recognized by their written digest, recorded once, and then kept without
/// being computed again.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_rows_without_a_recorded_input_are_noted_once() {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "noted".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let chat = crate::history::tests::chat();
    let write = async |expected: crate::history::Written| {
        let mut transaction = store.write(&identity).await.unwrap();
        let written = replace_chat(&mut transaction, &identity, &chat, &messages(40))
            .await
            .unwrap();
        transaction.commit().await.unwrap();
        assert_eq!(written, expected);
    };
    write(crate::history::Written {
        inserted: 40,
        ..Default::default()
    })
    .await;
    sqlx::query("UPDATE mash.messages SET input=NULL WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&store.pool)
        .await
        .unwrap();
    write(crate::history::Written {
        noted: 40,
        ..Default::default()
    })
    .await;
    write(crate::history::Written {
        kept: 40,
        ..Default::default()
    })
    .await;
    store.retire(&identity).await.unwrap();
}

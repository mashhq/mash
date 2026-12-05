use super::tests::{begin, message, start, upload};
use super::{HistoryStore, Identity};
use mash_silver::ingestion::Command;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one durable sequence spans interrupted deletion, queued chunks, retries and later scans"
)]
async fn postgres_ingestion_forget_drains_queued_sources_without_resurrection() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let store = HistoryStore::open(&url).await.unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "forget".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let commands = [
        start("scan"),
        begin("scan", "initial"),
        Command::AppendMessages {
            attempt: "initial".into(),
            offset: 0,
            messages: vec![message("private original")],
        },
        Command::CommitSource {
            attempt: "initial".into(),
            messages: 1,
        },
        begin("scan", "replacement"),
        Command::AppendMessages {
            attempt: "replacement".into(),
            offset: 0,
            messages: vec![message("private staged")],
        },
    ];
    for (index, command) in commands.into_iter().enumerate() {
        store
            .ingest(&identity, &upload(index as u64 + 1, command))
            .await
            .unwrap();
    }
    // Drop a transaction after every deletion write but before commit.
    let mut transaction = store.write(&identity).await.unwrap();
    let interrupted = crate::history::forget::forget(&mut transaction, &identity, "chat")
        .await
        .unwrap();
    assert!(interrupted.forgotten);
    transaction.rollback().await.unwrap();
    assert!(store.chat(&identity, "chat").await.unwrap().is_some());
    let result = store.forget(&identity, "chat").await.unwrap();
    assert!(result.forgotten);
    let same = store.forget(&identity, "chat").await.unwrap();
    assert_eq!(same.revision, result.revision);
    let persisted = HistoryStore::open(&url).await.unwrap();
    let mut next = message("private late chunk");
    next.id = "later".into();
    next.ordinal = 1;
    let append = upload(
        7,
        Command::AppendMessages {
            attempt: "replacement".into(),
            offset: 1,
            messages: vec![next],
        },
    );
    let accepted = persisted.ingest(&identity, &append).await.unwrap();
    assert_eq!(
        persisted.ingest(&identity, &append).await.unwrap(),
        accepted
    );
    let commit = upload(
        8,
        Command::CommitSource {
            attempt: "replacement".into(),
            messages: 2,
        },
    );
    let accepted = persisted.ingest(&identity, &commit).await.unwrap();
    assert_eq!(
        persisted.ingest(&identity, &commit).await.unwrap(),
        accepted
    );
    let commands = [
        begin("scan", "later"),
        Command::AppendMessages {
            attempt: "later".into(),
            offset: 0,
            messages: vec![message("private rescan")],
        },
        Command::CommitSource {
            attempt: "later".into(),
            messages: 1,
        },
    ];
    for (index, command) in commands.into_iter().enumerate() {
        persisted
            .ingest(&identity, &upload(index as u64 + 9, command))
            .await
            .unwrap();
    }
    assert!(persisted.chat(&identity, "chat").await.unwrap().is_none());
    for query in [
        "SELECT count(*) FROM mash.messages WHERE group_id=$1 AND node_id=$2",
        "SELECT count(*) FROM mash.source_messages WHERE group_id=$1 AND node_id=$2",
        "SELECT count(*) FROM mash.ingestion_messages WHERE group_id=$1 AND node_id=$2",
        "SELECT count(*) FROM mash.ingestion_attachments WHERE group_id=$1 AND node_id=$2",
        "SELECT count(*) FROM mash.attachments WHERE group_id=$1 AND node_id=$2",
    ] {
        let count: i64 = sqlx::query_scalar(query)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&persisted.pool)
            .await
            .unwrap();
        assert_eq!(count, 0, "retained rows from {query}");
    }
    let metadata: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT metadata FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_one(&persisted.pool)
    .await
    .unwrap();
    assert!(metadata.is_none());
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&persisted.pool)
        .await
        .unwrap();
}

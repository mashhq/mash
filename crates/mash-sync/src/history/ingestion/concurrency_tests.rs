use super::{HistoryStore, Identity, tests::*};
use mash_silver::ingestion::Command;
use std::time::Duration;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one concurrent sequence verifies receipts, independent machine locks and scoped deletion"
)]
async fn postgres_ingestion_concurrent_retries_and_machine_isolation() {
    let history = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let first = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "machine".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let second = Identity {
        node_id: "second".into(),
        ..first.clone()
    };
    let foreign = Identity {
        group_id: crate::history::token().unwrap(),
        ..first.clone()
    };
    for identity in [&first, &second, &foreign] {
        history.admit(identity).await.unwrap();
    }
    let command = upload(1, start("scan"));
    let (left, right) = tokio::join!(
        history.ingest(&first, &command),
        history.ingest(&first, &command)
    );
    assert_eq!(left.unwrap(), right.unwrap());
    let accepted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.ingestion_receipts WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&first.group_id)
    .bind(&first.node_id)
    .fetch_one(&history.pool)
    .await
    .unwrap();
    assert_eq!(accepted, 1);

    // Holding this machine's write transaction must leave other machines and
    // the same machine name in another group independently writable.
    let held = history.write(&first).await.unwrap();
    for identity in [&second, &foreign] {
        tokio::time::timeout(Duration::from_secs(5), history.ingest(identity, &command))
            .await
            .unwrap()
            .unwrap();
    }
    let next = upload(2, begin("scan", "attempt"));
    assert!(
        tokio::time::timeout(Duration::from_millis(100), history.ingest(&first, &next))
            .await
            .is_err()
    );
    held.rollback().await.unwrap();
    history.ingest(&first, &next).await.unwrap();
    let other = upload(2, begin("scan", "different-attempt"));
    assert!(history.ingest(&first, &other).await.is_err());
    history.ingest(&second, &other).await.unwrap();
    history.ingest(&foreign, &other).await.unwrap();

    for (identity, attempt, content) in [
        (&first, "attempt", "first machine"),
        (&second, "different-attempt", "second machine"),
        (&foreign, "different-attempt", "foreign group"),
    ] {
        history
            .ingest(
                identity,
                &upload(
                    3,
                    Command::AppendMessages {
                        attempt: attempt.into(),
                        offset: 0,
                        messages: vec![message(content)],
                    },
                ),
            )
            .await
            .unwrap();
        let commit = upload(
            4,
            Command::CommitSource {
                attempt: attempt.into(),
                messages: 1,
            },
        );
        let (left, right) = tokio::join!(
            history.ingest(identity, &commit),
            history.ingest(identity, &commit)
        );
        assert_eq!(left.unwrap(), right.unwrap());
        assert_eq!(
            history.chat_messages(identity, "chat").await.unwrap()[0].content,
            content
        );
    }
    history.forget(&first, "chat").await.unwrap();
    assert!(
        history
            .chat_messages(&first, "chat")
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        history.chat_messages(&second, "chat").await.unwrap()[0].content,
        "second machine"
    );
    assert_eq!(
        history.chat_messages(&foreign, "chat").await.unwrap()[0].content,
        "foreign group"
    );
    sqlx::query("DELETE FROM mash.machines WHERE group_id=ANY($1)")
        .bind(vec![first.group_id, foreign.group_id])
        .execute(&history.pool)
        .await
        .unwrap();
}

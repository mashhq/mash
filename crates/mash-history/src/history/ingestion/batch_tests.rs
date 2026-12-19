use super::{HistoryStore, ReceiptOrigin, Upload, tests};
use crate::shared::server::Identity;
use mash_ingest::ingestion::Command;

fn source(first: u64, attempt: &str, count: usize) -> [Upload; 3] {
    let mut begin = tests::begin("scan", attempt);
    if let Command::BeginSource { source, chat, .. } = &mut begin {
        source.key = attempt.repeat(64);
        chat.id = attempt.into();
        chat.source_session = Some(attempt.into());
    }
    let messages = (0..count)
        .map(|index| {
            let mut message = tests::message("message body");
            message.id = format!("{attempt}-{index}");
            message.ordinal = i64::try_from(index).unwrap();
            message
        })
        .collect();
    [
        tests::upload(first, begin),
        tests::upload(
            first + 1,
            Command::AppendMessages {
                attempt: attempt.into(),
                offset: 0,
                messages,
            },
        ),
        tests::upload(
            first + 2,
            Command::CommitSource {
                attempt: attempt.into(),
                messages: count as u64,
            },
        ),
    ]
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_ingestion_group_rolls_back_and_replays_both_source_commits() {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "machine".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    store
        .ingest(&identity, &tests::upload(1, tests::start("scan")))
        .await
        .unwrap();
    let mut uploads = Vec::from(source(2, "a", 4096));
    // The second chat opens on a superseded scan. A failed request must
    // leave the first chat and all six receipt sequences available to retry.
    uploads.push(tests::upload(5, tests::begin("wrong-scan", "b")));
    assert!(store.ingest_group(&identity, &uploads).await.is_err());
    uploads.pop();
    uploads.extend(source(5, "b", 1));
    let receipts = store.ingest_group(&identity, &uploads).await.unwrap();
    assert!(
        receipts
            .iter()
            .all(|(_, origin)| *origin == ReceiptOrigin::Accepted)
    );
    assert_eq!(receipts[2].0.history_revision, 1);
    assert_eq!(receipts[5].0.history_revision, 2);
    assert!(
        receipts
            .iter()
            .all(|(receipt, _)| receipt.outcome == mash_ingest::ingestion::Outcome::Applied)
    );
    let replayed = store.ingest_group(&identity, &uploads[2..]).await.unwrap();
    for ((expected, _), (actual, origin)) in receipts[2..].iter().zip(replayed) {
        assert_eq!(expected, &actual);
        assert!(origin == ReceiptOrigin::Replayed);
    }
}

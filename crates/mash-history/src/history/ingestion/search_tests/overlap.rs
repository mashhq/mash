use super::*;
use mash_ingest::ingestion::Upload;

async fn publish_source(
    store: &Store,
    identity: &Identity,
    first: u64,
    scan: &str,
    content: &str,
) -> Upload {
    for (index, command) in [
        start(scan),
        begin(scan, scan),
        Command::AppendMessages {
            attempt: scan.into(),
            offset: 0,
            messages: vec![message(content)],
        },
    ]
    .into_iter()
    .enumerate()
    {
        store
            .ingest(identity, &upload(index as u64 + first, command))
            .await
            .unwrap();
    }
    upload(
        first + 3,
        Command::CommitSource {
            attempt: scan.into(),
            messages: 1,
        },
    )
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant"]
async fn overlapping_search_receipts_replay_after_interrupted_publication() {
    let (history, identity, views, store) = fixture().await;
    let store = store
        .with_overlapping_ingestion_for_test()
        .with_views_partial_interruption();
    let commit = publish_source(&store, &identity, 1, "scan", "persistent search evidence").await;
    let receipt = store.ingest(&identity, &commit).await.unwrap();
    assert_eq!(receipt.history_revision, 1);
    assert_eq!(store.ingest(&identity, &commit).await.unwrap(), receipt);
    assert_eq!(history.counts(&identity).await.unwrap().messages, 1);
    assert!(!store.views_current(&identity).await.unwrap());

    let finish = upload(
        5,
        Command::FinishScan {
            scan: "scan".into(),
            complete: true,
        },
    );
    assert!(
        store
            .ingest(&identity, &finish)
            .await
            .unwrap_err()
            .error
            .message
            .contains("after document writes")
    );
    assert!(!store.views_current(&identity).await.unwrap());
    drop(store);

    let reopened = Store::new(
        history.clone(),
        views.clone(),
        64 * 1024 * 1024,
        std::slice::from_ref(&identity),
    )
    .with_overlapping_ingestion_for_test();
    assert_eq!(
        reopened
            .ingest(&identity, &finish)
            .await
            .unwrap()
            .history_revision,
        1
    );
    assert!(reopened.views_current(&identity).await.unwrap());
    let hits = reopened.search(&identity, query()).await.unwrap().lexical;
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].content, "persistent search evidence");

    let update = publish_source(
        &reopened,
        &identity,
        6,
        "update",
        "persistent revised evidence",
    )
    .await;
    reopened.ingest(&identity, &update).await.unwrap();
    let forgotten = reopened
        .forget(
            &identity,
            protocol::Forget {
                id: "chat".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert!(forgotten.forgotten);
    let nodes = std::collections::BTreeSet::from([identity.node_id.clone()]);
    assert!(
        views
            .search(&identity, query(), &nodes)
            .await
            .unwrap()
            .lexical
            .is_empty()
    );
    for metadata in [false, true] {
        views
            .api
            .delete_collection(&qdrant::collection(&identity.group_id, metadata))
            .await
            .unwrap();
    }
    history.retire(&identity).await.unwrap();
}

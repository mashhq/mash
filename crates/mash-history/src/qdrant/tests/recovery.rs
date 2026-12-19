//! Shared views are derived: losing it never loses history, and canonical history rebuilds it.
use super::*;

/// Delete this group's Qdrant collections, as if the views backend were lost.
async fn lose_views(fixture: &Fixture) {
    fixture.drop_views().await;
}

pub(super) async fn reconnect(fixture: &Fixture) -> Server {
    let views = Store::connect(
        (&fixture.url, &fixture.grpc_url),
        None,
        std::slice::from_ref(&fixture.identity.group_id),
        fixture.identity.dimensions,
        64 * 1024 * 1024,
        VectorIndex::default(),
        MemoryTier::Cached.into(),
    )
    .await
    .unwrap();
    views.select_views(&fixture.identity, false).await.unwrap();
    fixture.serve(views)
}

#[tokio::test]
async fn qdrant_lost_views_is_reported_and_an_ingestion_retry_rebuilds_it() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "durable"),
    )
    .await
    .unwrap();
    let retained = fixture.retained().await;
    let state = fixture.server.state(&fixture.identity).await.unwrap();
    lose_views(&fixture).await;
    let server = reconnect(&fixture).await;
    // History, revisions and metadata survive; views are reported missing.
    assert_eq!(fixture.retained().await, retained);
    assert_eq!(server.state(&fixture.identity).await.unwrap().revision, 1);
    let freshness = server.freshness(&fixture.identity).await.unwrap();
    assert!(!freshness.nodes[0].lexical_current);
    assert!(!freshness.nodes[0].views_current);
    assert_eq!(freshness.nodes[0].history_state, state.history_state);
    let threads = server
        .list_chats(&fixture.identity, crate::chat_catalog::Request::default())
        .await
        .unwrap();
    assert_eq!(threads.chats.len(), 1);
    assert!(
        server
            .search(&fixture.identity, fixture.query())
            .await
            .unwrap()
            .documents
            .is_empty()
    );
    // Replaying a durable receipt repairs missing views.
    ingest(&server, &fixture.identity, fixture.uploads(1, "durable"))
        .await
        .unwrap();
    assert_eq!(fixture.retained().await, retained);
    assert!(server.freshness(&fixture.identity).await.unwrap().nodes[0].views_current);
    assert_eq!(
        server
            .search(&fixture.identity, fixture.query())
            .await
            .unwrap()
            .semantic
            .len(),
        2
    );
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_pending_scan_skips_fresh_staging_refresh_and_repairs_on_replay() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let uploads = fixture.uploads(1, "durable");
    ingest(&fixture.server, &fixture.identity, uploads[..4].to_vec())
        .await
        .unwrap();
    assert!(
        !fixture
            .server
            .freshness(&fixture.identity)
            .await
            .unwrap()
            .nodes[0]
            .views_current
    );

    let staging = |sequence, index: usize| {
        Upload::new(
            uploads[index].instance.clone(),
            sequence,
            uploads[index].command.clone(),
        )
        .unwrap()
    };
    let interrupted = fixture
        .serve(fixture.store.clone())
        .with_views_interruption();
    let begin = staging(5, 1);
    let append = staging(6, 2);
    assert_eq!(
        interrupted
            .ingest(&fixture.identity, &begin)
            .await
            .unwrap()
            .history_revision,
        1,
    );
    let receipt = interrupted
        .ingest(&fixture.identity, &append)
        .await
        .unwrap();
    assert_eq!(receipt.history_revision, 1);
    assert!(
        interrupted
            .ingest(&fixture.identity, &append)
            .await
            .is_err(),
        "a staging replay must attempt search recovery",
    );

    lose_views(&fixture).await;
    let server = reconnect(&fixture).await;
    assert!(
        server
            .compatible_views(&fixture.identity)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        server.ingest(&fixture.identity, &append).await.unwrap(),
        receipt
    );
    let rebuilt = server
        .compatible_views(&fixture.identity)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rebuilt.input, Some(1));
    assert!(!rebuilt.certified);

    server
        .ingest(&fixture.identity, &staging(7, 3))
        .await
        .unwrap();
    server
        .ingest(&fixture.identity, &staging(8, 4))
        .await
        .unwrap();
    assert!(server.freshness(&fixture.identity).await.unwrap().nodes[0].views_current);
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_ingestion_commits_history_before_views_and_retry_repairs() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "first"),
    )
    .await
    .unwrap();
    let uploads = fixture.uploads(2, "second");
    // Stage without canonical changes before injecting the publication failure.
    ingest(&fixture.server, &fixture.identity, uploads[..3].to_vec())
        .await
        .unwrap();
    let interrupted = fixture
        .serve(fixture.store.clone())
        .with_views_interruption();
    let committed = interrupted
        .ingest(&fixture.identity, &uploads[3])
        .await
        .unwrap();
    assert_eq!(committed.history_revision, 2);
    assert_eq!(
        fixture
            .history
            .head(&fixture.identity)
            .await
            .unwrap()
            .unwrap()
            .revision,
        2
    );
    assert!(
        fixture
            .history
            .chat_messages(&fixture.identity, "thread")
            .await
            .unwrap()
            .iter()
            .all(|message| message.content.contains("second"))
    );
    let error = interrupted
        .search(&fixture.identity, fixture.query())
        .await
        .unwrap_err();
    assert_eq!(error.error.message, protocol::SEARCH_INDEX_STALE);
    let error = interrupted
        .ingest(&fixture.identity, &uploads[4])
        .await
        .unwrap_err();
    assert_eq!(error.error.message, "injected views certification failure");
    let server = reconnect(&fixture).await;
    assert!(!server.freshness(&fixture.identity).await.unwrap().nodes[0].views_current);
    let finish = server.ingest(&fixture.identity, &uploads[4]).await.unwrap();
    assert_eq!(finish.history_revision, 2);
    assert!(server.freshness(&fixture.identity).await.unwrap().nodes[0].views_current);
    let results = server
        .search(&fixture.identity, fixture.query())
        .await
        .unwrap();
    assert_eq!(results.semantic.len(), 2);
    assert!(
        results
            .documents
            .iter()
            .all(|message| message.projection.contains("second"))
    );
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_replay_interruption_never_leaves_current_metadata_and_retry_repairs() {
    use crate::store::ReplayFault;

    let fixture = Fixture::new(VectorIndex::default()).await;
    let models = crate::semantic::test_embeddings::Fixture::new(4);
    for fault in [ReplayFault::AfterDeletion, ReplayFault::AfterInvalidation] {
        ingest(
            &fixture.server,
            &fixture.identity,
            fixture.uploads(1, "durable"),
        )
        .await
        .unwrap();
        let retained = fixture.retained().await;
        let head = fixture.server.state(&fixture.identity).await.unwrap();
        assert!(
            fixture
                .server
                .freshness(&fixture.identity)
                .await
                .unwrap()
                .nodes[0]
                .views_current
        );
        let interrupted = fixture
            .serve(fixture.store.clone())
            .with_replay_fault(fault);
        let error = interrupted
            .replay(&fixture.identity, models.path())
            .await
            .unwrap_err();
        assert_eq!(error.error.message, "injected replay interruption");
        drop(interrupted);

        // A new service handle must observe the durable stale marker. This is
        // a boundary interruption, not a claim of process/power-loss testing.
        let reopened = reconnect(&fixture).await;
        let freshness = reopened.freshness(&fixture.identity).await.unwrap();
        assert!(!freshness.nodes[0].views_current);
        assert!(!freshness.nodes[0].lexical_current);
        assert_eq!(freshness.nodes[0].history_state, head.history_state);
        assert_eq!(fixture.retained().await, retained);
        assert!(
            reopened
                .search(&fixture.identity, fixture.query())
                .await
                .is_err()
        );

        reopened
            .replay(&fixture.identity, models.path())
            .await
            .unwrap();
        assert!(reopened.freshness(&fixture.identity).await.unwrap().nodes[0].views_current);
        assert_eq!(fixture.retained().await, retained);
        let results = reopened
            .search(&fixture.identity, fixture.query())
            .await
            .unwrap();
        assert_eq!(results.lexical.len(), 2);
        assert_eq!(results.semantic.len(), 2);
    }
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_replay_reconstructs_all_views_from_shared_history() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "replayed"),
    )
    .await
    .unwrap();
    let retained = fixture.retained().await;
    lose_views(&fixture).await;
    let server = reconnect(&fixture).await;
    let models = crate::semantic::test_embeddings::Fixture::new(4);
    let replayed = server
        .replay(&fixture.identity, models.path())
        .await
        .unwrap();
    assert_eq!(replayed.chats, 1);
    assert_eq!(replayed.messages, 2);
    assert_eq!(replayed.embeddings, 2);
    assert_eq!(fixture.retained().await, retained);
    let freshness = server.freshness(&fixture.identity).await.unwrap();
    assert!(freshness.nodes[0].lexical_current);
    assert!(freshness.nodes[0].views_current);
    let results = server
        .search(&fixture.identity, fixture.query())
        .await
        .unwrap();
    assert_eq!(results.lexical.len(), 2);
    assert_eq!(results.semantic.len(), 2);
    let view = server
        .view(
            &fixture.identity,
            protocol::View {
                node_id: fixture.identity.node_id.clone(),
                id: "message-1".into(),
                context: 1,
                content: crate::storage::MessageContent::Canonical,
            },
        )
        .await
        .unwrap();
    assert_eq!(view.messages.len(), 2);
    fixture.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn qdrant_retire_removes_history_and_accepts_a_new_installation() {
    use crate::store::RetireFault;

    for fault in [RetireFault::AfterDocuments, RetireFault::AfterInvalidation] {
        let fixture = Fixture::new(VectorIndex::default()).await;
        ingest(
            &fixture.server,
            &fixture.identity,
            fixture.uploads(1, "durable"),
        )
        .await
        .unwrap();
        let mut replacement = fixture.uploads(1, "fresh");
        for upload in &mut replacement {
            upload.instance = "replacement-installation".into();
        }
        assert!(
            fixture
                .server
                .ingest(&fixture.identity, &replacement[0])
                .await
                .is_err()
        );
        let retained = fixture.retained().await;
        let interrupted = fixture
            .serve(fixture.store.clone())
            .with_retire_fault(fault);
        assert_eq!(
            interrupted
                .retire(&fixture.identity)
                .await
                .unwrap_err()
                .error
                .message,
            "injected retire interruption"
        );
        drop(interrupted);
        let reopened = reconnect(&fixture).await;
        assert_eq!(fixture.retained().await, retained);
        assert!(!reopened.freshness(&fixture.identity).await.unwrap().nodes[0].views_current);
        let retired = reopened.retire(&fixture.identity).await.unwrap();
        assert_eq!((retired.chats, retired.messages), (1, 2));
        assert_eq!(reopened.state(&fixture.identity).await.unwrap().revision, 0);
        assert!(
            reopened
                .list_chats(&fixture.identity, crate::chat_catalog::Request::default())
                .await
                .unwrap()
                .chats
                .is_empty()
        );
        ingest(&reopened, &fixture.identity, replacement)
            .await
            .unwrap();
        let freshness = reopened.freshness(&fixture.identity).await.unwrap();
        assert!(freshness.nodes[0].lexical_current && freshness.nodes[0].views_current);
        let results = reopened
            .search(&fixture.identity, fixture.query())
            .await
            .unwrap();
        assert_eq!(results.semantic.len(), 2);
        assert!(
            results
                .documents
                .iter()
                .all(|document| document.projection.contains("fresh"))
        );
        fixture.cleanup().await;
    }
}

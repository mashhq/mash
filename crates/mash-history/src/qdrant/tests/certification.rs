use super::*;

#[tokio::test]
async fn qdrant_certification_requires_inference_for_every_eligible_native_unit() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    let missing = tempfile::tempdir().unwrap();
    let without_models = fixture
        .serve(fixture.store.clone())
        .with_models(missing.path().to_owned());
    ingest(
        &without_models,
        &fixture.identity,
        fixture.uploads(1, "retained"),
    )
    .await
    .unwrap();
    let canonical = fixture.retained().await;
    let before = without_models.state(&fixture.identity).await.unwrap();
    let freshness = without_models.freshness(&fixture.identity).await.unwrap();
    assert!(freshness.nodes[0].lexical_current);
    assert!(!freshness.nodes[0].views_current);
    assert!(
        !without_models
            .views_current(&fixture.identity)
            .await
            .unwrap()
    );
    let partial = without_models
        .compatible_views(&fixture.identity)
        .await
        .unwrap()
        .unwrap();
    assert!(!partial.projections.get("thread").unwrap().complete);
    assert_eq!(partial.projections.get("thread").unwrap().embeddings, 0);
    let mut words = fixture.query();
    words.intent = crate::views::exact::Intent::ExactMention;
    words.vector.clear();
    assert_eq!(
        without_models
            .search(&fixture.identity, words)
            .await
            .unwrap()
            .lexical
            .len(),
        2
    );
    fixture
        .server
        .replay(&fixture.identity, fixture.models.path())
        .await
        .unwrap();
    assert!(
        fixture
            .server
            .views_current(&fixture.identity)
            .await
            .unwrap()
    );
    let current = fixture
        .server
        .compatible_views(&fixture.identity)
        .await
        .unwrap()
        .unwrap();
    let built = current.projections.get("thread").unwrap();
    assert!(built.complete);
    assert_eq!(built.embeddings, 2);
    assert_eq!(fixture.retained().await, canonical);
    assert_eq!(
        fixture
            .server
            .state(&fixture.identity)
            .await
            .unwrap()
            .silver_revision,
        before.silver_revision
    );
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_certification_keeps_complete_preferred_chat_over_partial_alternate() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "retained"),
    )
    .await
    .unwrap();
    let mut partial = fixture
        .server
        .compatible_views(&fixture.identity)
        .await
        .unwrap()
        .unwrap();
    let mut projection = partial.projections.get("thread").unwrap().clone();
    projection.complete = false;
    projection.embeddings = 0;
    partial.projections.insert("thread".into(), projection);
    let mut second = Fixture::chat();
    second.id = "another-thread".into();
    let mut messages = fixture.messages("second");
    for message in &mut messages {
        message.id = format!("another-{}", message.id);
        message.chat_id = second.id.clone();
    }
    ingest(
        &fixture.server,
        &fixture.identity,
        ingestion::source_uploads(6, "second-scan", second, &messages),
    )
    .await
    .unwrap();
    let complete = fixture
        .server
        .compatible_views(&fixture.identity)
        .await
        .unwrap()
        .unwrap();
    assert!(complete.input > partial.input);
    assert_eq!(
        complete.projections.get("thread").unwrap().fingerprint,
        partial.projections.get("thread").unwrap().fingerprint
    );
    let canonical = fixture.retained().await;
    for (stored, incoming) in [(&complete, &partial), (&partial, &complete)] {
        fixture
            .server
            .put_views(&fixture.identity, stored)
            .await
            .unwrap();
        fixture
            .server
            .certify(
                &fixture.identity,
                incoming.clone(),
                &crate::shared::activity::Progress::default(),
            )
            .await
            .unwrap();
        let merged = fixture
            .server
            .compatible_views(&fixture.identity)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            merged.projections.get("thread"),
            complete.projections.get("thread")
        );
        assert_eq!(merged.projections.chats().count(), 2);
        assert_eq!(merged.input, complete.input);
        assert!(
            fixture
                .server
                .views_current(&fixture.identity)
                .await
                .unwrap()
        );
        assert_eq!(fixture.retained().await, canonical);
    }
    fixture.cleanup().await;
}

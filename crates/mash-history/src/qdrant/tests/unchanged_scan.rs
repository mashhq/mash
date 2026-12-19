use super::*;
use mash_ingest::ingestion::Observation;

fn unchanged_scan(fixture: &Fixture) -> Vec<Upload> {
    let first = fixture.uploads(1, "durable");
    let next = fixture.uploads(2, "durable");
    let Command::BeginSource { source, stamp, .. } = &first[1].command else {
        panic!("expected a committed source");
    };
    let start = &next[0];
    let Command::StartScan { scan, .. } = &start.command else {
        panic!("expected a scan start");
    };
    let observe = Command::ObserveSource {
        scan: scan.clone(),
        source: source.clone(),
        stamp: stamp.clone(),
    };
    let batch = Command::ObserveSources {
        scan: scan.clone(),
        sources: vec![Observation {
            source: source.clone(),
            stamp: stamp.clone(),
        }],
    };
    let finish = next.last().unwrap().command.clone();
    [start.command.clone(), observe, batch, finish]
        .into_iter()
        .zip(start.sequence..)
        .map(|(command, sequence)| Upload::new(start.instance.clone(), sequence, command).unwrap())
        .collect()
}

#[tokio::test]
async fn qdrant_unchanged_scan_reuses_views_without_certifying_pending_history() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "durable"),
    )
    .await
    .unwrap();
    let original = fixture
        .server
        .compatible_views(&fixture.identity)
        .await
        .unwrap()
        .unwrap();
    assert!(original.certified);
    let interrupted = fixture
        .serve(fixture.store.clone())
        .with_views_interruption();
    let scan = unchanged_scan(&fixture);
    for upload in &scan[..3] {
        let receipt = interrupted.ingest(&fixture.identity, upload).await.unwrap();
        assert_eq!(receipt.history_revision, 1);
    }
    let error = interrupted
        .search(&fixture.identity, fixture.query())
        .await
        .unwrap_err();
    assert_eq!(error.error.message, protocol::SEARCH_INDEX_STALE);
    let freshness = interrupted.freshness(&fixture.identity).await.unwrap();
    assert!(!freshness.nodes[0].views_current);
    assert!(!freshness.nodes[0].lexical_current);
    assert_eq!(
        interrupted
            .compatible_views(&fixture.identity)
            .await
            .unwrap(),
        Some(original.clone())
    );
    assert!(
        interrupted
            .ingest(&fixture.identity, &scan[2])
            .await
            .is_err(),
        "a replay during pending coverage must still try search recovery"
    );

    let receipt = interrupted
        .ingest(&fixture.identity, &scan[3])
        .await
        .unwrap();
    assert_eq!(receipt.history_revision, 1);
    let freshness = interrupted.freshness(&fixture.identity).await.unwrap();
    assert!(freshness.nodes[0].views_current && freshness.nodes[0].lexical_current);
    assert_eq!(
        interrupted
            .compatible_views(&fixture.identity)
            .await
            .unwrap(),
        Some(original)
    );
    assert_eq!(fixture.search().await.semantic.len(), 2);
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_finishing_an_unchanged_scan_recovers_missing_views() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "durable"),
    )
    .await
    .unwrap();
    let scan = unchanged_scan(&fixture);
    ingest(&fixture.server, &fixture.identity, scan[..3].to_vec())
        .await
        .unwrap();
    fixture.drop_views().await;
    let server = super::recovery::reconnect(&fixture).await;
    assert!(
        server
            .compatible_views(&fixture.identity)
            .await
            .unwrap()
            .is_none()
    );

    let receipt = server.ingest(&fixture.identity, &scan[3]).await.unwrap();
    assert_eq!(receipt.history_revision, 1);
    let freshness = server.freshness(&fixture.identity).await.unwrap();
    assert!(freshness.nodes[0].views_current && freshness.nodes[0].lexical_current);
    let hits = server
        .search(&fixture.identity, fixture.query())
        .await
        .unwrap();
    assert_eq!(hits.semantic.len(), 2);
    fixture.cleanup().await;
}

#[tokio::test]
async fn qdrant_finishing_an_unchanged_scan_repairs_an_uncertified_marker() {
    let fixture = Fixture::new(VectorIndex::default()).await;
    ingest(
        &fixture.server,
        &fixture.identity,
        fixture.uploads(1, "durable"),
    )
    .await
    .unwrap();
    let mut views = fixture
        .server
        .compatible_views(&fixture.identity)
        .await
        .unwrap()
        .unwrap();
    // Older metadata defaults to uncertified when the marker is absent.
    assert!(views.history.is_some() && views.projections.complete());
    views.certified = false;
    fixture
        .server
        .put_views(&fixture.identity, &views)
        .await
        .unwrap();
    let freshness = fixture.server.freshness(&fixture.identity).await.unwrap();
    assert!(freshness.nodes[0].lexical_current);
    assert!(!freshness.nodes[0].views_current);

    ingest(&fixture.server, &fixture.identity, unchanged_scan(&fixture))
        .await
        .unwrap();
    assert!(
        fixture
            .server
            .views_current(&fixture.identity)
            .await
            .unwrap()
    );
    assert_eq!(fixture.search().await.semantic.len(), 2);
    fixture.cleanup().await;
}

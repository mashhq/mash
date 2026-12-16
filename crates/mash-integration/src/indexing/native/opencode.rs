use super::*;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_opencode_reads_wal_and_preserves_history_on_malformed_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("opencode.db");
    let upstream = mash_silver::test_support::opencode::fixture(&path);
    let fixture = Fixture::new(dir.path(), Provider::Opencode, &path).await;
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 2);
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);
    let main = std::fs::read(&path).unwrap();
    upstream
        .execute(
            "UPDATE part SET data=?1 WHERE id='part1'",
            [r#"{"type":"text","text":"updated WAL evidence"}"#],
        )
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), main);
    fixture.index().await.unwrap();
    assert!(
        fixture
            .rows()
            .await
            .iter()
            .any(|row| row.projection == "updated WAL evidence")
    );
    let prior = fixture.snapshot().await;
    let checkpoints = fixture.checkpoints();
    upstream
        .execute(
            "UPDATE session_message SET data='not-json' WHERE id='user'",
            [],
        )
        .unwrap();
    assert!(fixture.index().await.is_err());
    fixture.assert_retained(&prior, &checkpoints).await;
    upstream
        .execute(
            "UPDATE session_message SET data=?1 WHERE id='user'",
            [r#"{"text":"Fix the cBioPortal importer"}"#],
        )
        .unwrap();
    upstream.execute_batch("DELETE FROM session WHERE id='beta'; DELETE FROM message WHERE session_id='beta'; DELETE FROM part WHERE session_id='beta';").unwrap();
    fixture.index().await.unwrap();
    let counts = fixture
        .service
        .store
        .history()
        .counts(&fixture.service.identity)
        .await
        .unwrap();
    assert_eq!(counts.chats, 1);
    fixture.cleanup().await;
}

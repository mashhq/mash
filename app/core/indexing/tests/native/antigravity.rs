use super::*;
use mash_silver::antigravity::fixture::{Blob, fixture, write, write_case};
use rusqlite::{Connection, params};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_antigravity_preserves_history_on_corrupt_updates_and_rewinds() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path());
    let service = Fixture::new(dir.path(), Provider::Antigravity, &path).await;
    service.index().await.unwrap();
    let prior = service.snapshot().await;
    let checkpoints = service.checkpoints();
    let rows = service.rows().await;
    assert_eq!(rows.len(), 12);
    let writer = Connection::open(&path).unwrap();
    for sql in [
        "UPDATE steps SET step_type=15 WHERE idx=0",
        "UPDATE steps SET step_format=99 WHERE idx=0",
        "UPDATE steps SET step_payload=x'80' WHERE idx=0",
        "UPDATE steps SET metadata=x'00' WHERE idx=0",
    ] {
        let row = &fixture().root_before_mutation.dialogue_steps.remove(0);
        writer.execute(sql, []).unwrap();
        assert!(service.index().await.is_err());
        service.assert_retained(&prior, &checkpoints).await;
        writer.execute("UPDATE steps SET step_type=?1,step_format=?2,step_payload=?3,metadata=?4 WHERE idx=0", params![row.step_type,row.step_format,row.step_payload.bytes(),row.metadata.as_ref().map(Blob::bytes)]).unwrap();
    }
    writer
        .execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; DELETE FROM steps WHERE idx>2;",
        )
        .unwrap();
    service.index().await.unwrap();
    let after = service.rows().await;
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].id, rows[0].id);
    assert_eq!(after[1].id, rows[1].id);
    assert_eq!(service.index().await.unwrap().unchanged_sources, 1);
    service.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_antigravity_mixed_roots_retain_readable_sources_and_report_rejections() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("conversations");
    std::fs::create_dir(&root).unwrap();
    write(&root);
    write_case(&root, &fixture().fork);
    std::fs::write(
        root.join("23f02797-0000-4000-8000-000000000000.pb"),
        [0x98, 0x45, 0xd5],
    )
    .unwrap();
    let staging = dir.path().join("staging");
    std::fs::create_dir(&staging).unwrap();
    let newer = write_case(&staging, &fixture().fork);
    Connection::open(&newer)
        .unwrap()
        .pragma_update(None, "user_version", 2)
        .unwrap();
    let newer_path = root.join("60000000-0000-4000-8000-000000000002.db");
    std::fs::rename(newer, &newer_path).unwrap();
    let unreadable = root.join("60000000-0000-4000-8000-000000000003.db");
    std::fs::write(&unreadable, b"not a database").unwrap();
    let service = Fixture::new(dir.path(), Provider::Antigravity, &root).await;
    let summary = service.index().await.unwrap();
    assert_eq!(summary.uploaded_sources, 2);
    assert_eq!(summary.rejected_sources, 2);
    assert_eq!(summary.incomplete_scans, 1);
    assert_eq!(summary.malformed_records, 0);
    let mut rejected = summary
        .record_diagnostics
        .samples
        .iter()
        .map(|issue| {
            assert_eq!(
                issue.category,
                mash_silver::diagnostics::Category::UnsupportedFormat
            );
            assert_eq!(issue.provider, Provider::Antigravity);
            issue.source.clone()
        })
        .collect::<Vec<_>>();
    rejected.sort();
    assert_eq!(rejected, vec![newer_path, unreadable]);
    assert_eq!(
        service
            .service
            .store
            .history()
            .counts(&service.service.identity)
            .await
            .unwrap()
            .chats,
        2
    );
    service.cleanup().await;
}

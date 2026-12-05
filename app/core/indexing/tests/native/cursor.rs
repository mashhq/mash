use super::*;
use mash_silver::test_support::cursor::*;
use rusqlite::params;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_cursor_preserves_history_and_checkpoint_on_invalid_blobs() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(dir.path());
    let connection = fixture(&path);
    let fixture = Fixture::new(dir.path(), Provider::Cursor, &path).await;
    fixture.index().await.unwrap();
    assert_eq!(fixture.rows().await.len(), 7);
    let prior = fixture.snapshot().await;
    let checkpoints = fixture.checkpoints();
    let root = root(&connection);
    let target = hex::encode(&root.messages[2]);
    let original: Vec<u8> = connection
        .query_row("SELECT data FROM blobs WHERE id=?1", [&target], |row| {
            row.get(0)
        })
        .unwrap();
    for data in [
        None,
        Some(b"corrupt".to_vec()),
        Some(vec![0; 8 * 1024 * 1024 + 1]),
    ] {
        connection
            .execute("DELETE FROM blobs WHERE id=?1", [&target])
            .unwrap();
        if let Some(data) = data {
            connection
                .execute("INSERT INTO blobs VALUES(?1,?2)", params![&target, data])
                .unwrap();
        }
        assert!(fixture.index().await.is_err());
        fixture.assert_retained(&prior, &checkpoints).await;
    }
    connection
        .execute(
            "INSERT OR REPLACE INTO blobs VALUES(?1,?2)",
            params![target, original],
        )
        .unwrap();
    let mut malformed = root.clone();
    malformed
        .messages
        .push(put(&connection, b"{\"role\":\"user\","));
    checkpoint(&connection, &malformed);
    assert!(fixture.index().await.is_err());
    fixture.assert_retained(&prior, &checkpoints).await;
    checkpoint(&connection, &root);
    fixture.index().await.unwrap();
    assert_eq!(fixture.snapshot().await, prior);
    fixture.cleanup().await;
}

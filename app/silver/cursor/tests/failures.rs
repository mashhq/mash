use super::*;

#[test]
fn missing_corrupt_oversized_and_malformed_blobs_preserve_previous_index() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(dir.path());
    let connection = fixture(&path);
    let database = dir.path().join("index.sqlite3");
    let mut storage = Storage::open_writer(&database).unwrap();
    index(&mut storage, &options(&path)).unwrap();
    storage.commit_writer().unwrap();
    drop(storage);
    let sources = crate::silver::discovered_sources(Provider::Cursor, std::slice::from_ref(&path));
    let source = &sources[0];
    let stamp = source.stamp().unwrap();
    let root = root(&connection);
    let target = hex::encode(&root.messages[2]);
    let original: Vec<u8> = connection
        .query_row("SELECT data FROM blobs WHERE id=?1", [&target], |r| {
            r.get(0)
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
        assert!(parse(&source.identity).is_err());
        let mut storage = Storage::open_writer(&database).unwrap();
        assert!(index(&mut storage, &options(&path)).is_err());
        storage.commit_writer().unwrap();
        assert_eq!(storage.counts().unwrap().messages, 7);
        assert!(
            storage
                .source_checkpoint_matches(Provider::Cursor, &source.identity, &stamp)
                .unwrap()
        );
        assert_eq!(
            crate::storage::test_support::projections_with_text(
                &storage,
                "cbioportal",
                Some(Provider::Cursor)
            )
            .len(),
            2
        );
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
    assert!(parse(&source.identity).is_err());
    checkpoint(&connection, &root);
    let mut storage = Storage::open_writer(&database).unwrap();
    index(&mut storage, &options(&path)).unwrap();
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().messages, 7);
}

use super::*;

enum Damage {
    Missing,
    Text(String),
    Blob(Vec<u8>),
}

#[test]
fn incomplete_or_invalid_records_preserve_previous_index_and_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let path = path(dir.path());
    let connection = fixture(&path);
    let db = dir.path().join("index.sqlite3");
    let mut storage = Storage::open_writer(&db).unwrap();
    index(&mut storage, &options(&path)).unwrap();
    storage.commit_writer().unwrap();
    drop(storage);
    let source = super::super::super::discover(&path).unwrap().remove(0);
    let stamp = source.stamp().unwrap();
    let key = bubble_key("request-1");
    let original: String = connection
        .query_row("SELECT value FROM cursorDiskKV WHERE key=?1", [&key], |r| {
            r.get(0)
        })
        .unwrap();
    for damage in [
        Damage::Missing,
        Damage::Text("invalid JSON".into()),
        Damage::Text("x".repeat(8 * 1024 * 1024 + 1)),
        Damage::Blob(original.as_bytes().to_vec()),
    ] {
        connection
            .execute("DELETE FROM cursorDiskKV WHERE key=?1", [&key])
            .unwrap();
        match damage {
            Damage::Missing => {}
            Damage::Text(value) => {
                connection
                    .execute(
                        "INSERT INTO cursorDiskKV VALUES(?1,?2)",
                        params![&key, value],
                    )
                    .unwrap();
            }
            Damage::Blob(value) => {
                connection
                    .execute(
                        "INSERT INTO cursorDiskKV VALUES(?1,?2)",
                        params![&key, value],
                    )
                    .unwrap();
            }
        }
        let mut storage = Storage::open_writer(&db).unwrap();
        assert!(index(&mut storage, &options(&path)).is_err());
        storage.commit_writer().unwrap();
        assert_eq!(storage.counts().unwrap().messages, 8);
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
            "INSERT OR REPLACE INTO cursorDiskKV VALUES(?1,?2)",
            params![&key, &original],
        )
        .unwrap();
    let mut root: Root = read(&connection, root_key());
    root.full_conversation_headers_only.push(models::Header {
        bubble_id: "request-1".into(),
        kind: Kind::Human,
        created_at: None,
        is_display_only: false,
    });
    write(&connection, root_key(), &root);
    assert!(parsed_error(&path).contains("duplicate"));
    root.full_conversation_headers_only.pop();
    root.version = 19;
    write(&connection, root_key(), &root);
    // A root saved by another Cursor release rejects its own chat rather
    // than failing the pass.
    let other = super::super::super::discover(&path).unwrap().remove(0);
    let rejected = super::super::super::parse(&other.identity).unwrap();
    assert!(rejected.chat.is_none() && rejected.first_record_issue.is_some());
    root.version = 18;
    root.composer_id = "wrong".into();
    write(&connection, root_key(), &root);
    assert!(parsed_error(&path).contains("composer identity"));
    root.composer_id = "fixture-ide-session".into();
    root.conversation_state = Some("~not-base64".into());
    write(&connection, root_key(), &root);
    assert!(parsed_error(&path).contains("state encoding"));
}
fn parsed_error(path: &Path) -> String {
    let source = super::super::super::discover(path)
        .unwrap()
        .remove(0)
        .identity;
    super::super::super::parse(&source)
        .err()
        .unwrap()
        .error
        .message
}

use super::*;

fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Connection) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("silver.sqlite3");
    let mut connection = Connection::open(&path).unwrap();
    crate::storage::schema::initialize_silver(&mut connection).unwrap();
    connection.execute_batch("INSERT INTO chats(id,provider,title,source_path) VALUES('chat','codex','Example','/private/bronze/file'); INSERT INTO messages(id,chat_id,ordinal,role,content_packed,fingerprint) VALUES('message','chat',0,'user',silver_pack('hello'),'fingerprint');").unwrap();
    (directory, path, connection)
}

#[test]
fn analytics_source_is_complete_canonical_and_stable() {
    let (_directory, path, connection) = fixture();
    let first = snapshot(&path, "machine", redaction::Policy::ON).unwrap();
    assert_eq!(first.chats.len(), 1);
    assert_eq!(first.messages[0].content, "hello");
    assert_eq!(first.sources[0].node, "machine");
    let encoded = serde_json::to_string(&first).unwrap();
    assert!(!encoded.contains("/private/bronze"));
    assert!(!encoded.contains("source_path"));
    assert_eq!(
        first.snapshot_id,
        snapshot(&path, "machine", redaction::Policy::ON)
            .unwrap()
            .snapshot_id
    );
    connection
        .execute(
            "UPDATE messages SET content_packed=silver_pack('changed')",
            [],
        )
        .unwrap();
    let changed = snapshot(&path, "machine", redaction::Policy::ON).unwrap();
    assert_ne!(first.snapshot_id, changed.snapshot_id);
    connection
        .execute(
            "INSERT INTO tombstones(provider,chat_id,forgotten_at) VALUES('codex','chat',1)",
            [],
        )
        .unwrap();
    let removed = snapshot(&path, "machine", redaction::Policy::ON).unwrap();
    assert!(removed.chats.is_empty());
    assert!(removed.messages.is_empty());
    assert_ne!(changed.snapshot_id, removed.snapshot_id);
}

#[test]
fn analytics_source_rejects_foreign_schema_without_mutation() {
    let (_directory, path, connection) = fixture();
    connection
        .pragma_update(None, "user_version", 9999)
        .unwrap();
    assert!(snapshot(&path, "local", redaction::Policy::ON).is_err());
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        9999
    );
}

#[test]
fn analytics_memory_revisions_and_forgotten_evidence_change_identity() {
    let (_directory, path, connection) = fixture();
    let body=serde_json::json!({"statement":"Remember the test","rationale":"","review":"established","details":{"kind":"note","state":"active"},"effective_at":null,"recorded_by":"test"}).to_string();
    connection.execute("INSERT INTO records(id,owner,kind,scope,revision) VALUES('record','owner','note','{\"kind\":\"personal\"}',1)",[]).unwrap();
    connection.execute("INSERT INTO record_revisions(record_id,revision,body,recorded_at) VALUES('record',1,?1,1)",[&body]).unwrap();
    connection.execute("INSERT INTO record_evidence(record_id,revision,position,chat_id,message_id,fingerprint,quote) VALUES('record',1,0,'chat','message','fingerprint','hello')",[]).unwrap();
    let first = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    assert_eq!(first.memories.len(), 1);
    assert_eq!(first.evidence.len(), 1);
    let changed_body = body.replace("Remember the test", "Remember the revision");
    connection.execute("INSERT INTO record_revisions(record_id,revision,body,recorded_at) VALUES('record',2,?1,2)",[changed_body]).unwrap();
    connection
        .execute("UPDATE records SET revision=2", [])
        .unwrap();
    let updated = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    assert_eq!(first.sources[0].revision, updated.sources[0].revision);
    assert_ne!(
        first.sources[0].record_revision,
        updated.sources[0].record_revision
    );
    assert_ne!(first.snapshot_id, updated.snapshot_id);
    connection
        .execute("UPDATE records SET revision=1", [])
        .unwrap();
    connection
        .execute("UPDATE messages SET fingerprint='changed'", [])
        .unwrap();
    let stale = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    assert!(stale.memories.is_empty());
    assert!(stale.evidence.is_empty());
    connection
        .execute("UPDATE messages SET fingerprint='fingerprint'", [])
        .unwrap();
    connection
        .execute("UPDATE records SET forgotten=1", [])
        .unwrap();
    let forgotten = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    assert!(forgotten.memories.is_empty());
    assert!(forgotten.evidence.is_empty());
}

use super::*;

#[test]
fn analytics_scope_keeps_all_roles_and_restricts_metadata_without_clipping_spans() {
    let (_directory, path, connection) = tests::fixture();
    connection.execute_batch("UPDATE chats SET project='mash',created_at=1,updated_at=1000;
        UPDATE messages SET created_at=100;
        INSERT INTO chats(id,provider,title,project) VALUES('worker','codex','Worker','mash'),('empty','codex','Empty','mash');
        INSERT INTO chat_subagents(chat_id,role) VALUES('worker','worker');
        INSERT INTO turns(id,chat_id,revision,boundary,closed,created_at,updated_at) VALUES('turn','chat','r1','start',1,1,1000);
        UPDATE messages SET turn_id='turn';
        INSERT INTO messages(id,chat_id,ordinal,role,content_packed,created_at,turn_id) VALUES
        ('assistant','chat',1,'assistant',silver_pack('explanation'),101,'turn'),
        ('tool','chat',2,'tool',silver_pack('private output'),102,'turn'),
        ('unknown','chat',3,'user',silver_pack('unknown time'),NULL,'turn'),
        ('later','chat',4,'user',silver_pack('later text'),103,'turn'),
        ('worker-message','worker',0,'user',silver_pack('delegation'),101,NULL);").unwrap();
    let scope = SnapshotScope {
        start: Some(100),
        end: Some(103),
        projects: Some(vec!["mash".into()]),
        exclude_subagents: true,
        ..Default::default()
    };
    let selected = snapshot_scoped(&path, "machine", redaction::Policy::ON, &scope).unwrap();
    assert_eq!(
        selected
            .messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        vec!["assistant", "message", "tool"]
    );
    assert_eq!(selected.chats.len(), 1);
    assert_eq!(selected.chats[0].started_at, Some(1));
    assert_eq!(selected.turns.len(), 1);
    assert_eq!(selected.turns[0].updated_at, Some(1000));
    assert_eq!(selected.scope, Some(scope.clone()));
    assert_eq!(selected.excluded_undated_messages, 1);
    assert_eq!(
        selected.snapshot_id,
        snapshot_scoped(&path, "machine", redaction::Policy::ON, &scope)
            .unwrap()
            .snapshot_id
    );
    let foreign = SnapshotScope {
        chats: Some(vec![ChatRef {
            source_id: "other".into(),
            chat_id: "chat".into(),
        }]),
        ..Default::default()
    };
    let empty = snapshot_scoped(&path, "machine", redaction::Policy::ON, &foreign).unwrap();
    assert!(empty.messages.is_empty());
    assert!(empty.chats.is_empty());
    assert!(empty.turns.is_empty());
    assert_eq!(empty.sources[0].node, "machine");
}

#[test]
fn analytics_scope_memories_require_selected_current_evidence() {
    let (_directory, path, connection) = tests::fixture();
    let body = serde_json::json!({"statement":"Remember the test","rationale":"","review":"established","details":{"kind":"note","state":"active"},"effective_at":null,"recorded_by":"test"}).to_string();
    connection.execute_batch("UPDATE messages SET created_at=100;
        INSERT INTO messages(id,chat_id,ordinal,role,content_packed,fingerprint,created_at) VALUES('later','chat',1,'user','later','later-fp',200);
        INSERT INTO records(id,owner,kind,scope,revision) VALUES('linked','owner','note','{}',1),('unlinked','owner','note','{}',1);").unwrap();
    for id in ["linked", "unlinked"] {
        connection.execute("INSERT INTO record_revisions(record_id,revision,body,recorded_at) VALUES(?1,1,?2,1)", [id, &body]).unwrap();
    }
    connection.execute_batch("INSERT INTO record_evidence(record_id,revision,position,chat_id,message_id,fingerprint,quote) VALUES
        ('linked',1,0,'chat','message','fingerprint','hello'),
        ('linked',1,1,'chat','later','later-fp','later');").unwrap();
    assert_eq!(
        snapshot(&path, "local", redaction::Policy::ON)
            .unwrap()
            .memories
            .len(),
        2
    );
    let scope = SnapshotScope {
        end: Some(150),
        ..Default::default()
    };
    let selected = snapshot_scoped(&path, "local", redaction::Policy::ON, &scope).unwrap();
    assert_eq!(selected.memories.len(), 1);
    assert_eq!(selected.evidence.len(), 1);
    assert_eq!(selected.evidence[0].message_id, "message");
    connection
        .execute(
            "UPDATE messages SET fingerprint='changed' WHERE id='later'",
            [],
        )
        .unwrap();
    let stale = snapshot_scoped(&path, "local", redaction::Policy::ON, &scope).unwrap();
    assert!(stale.memories.is_empty());
    assert!(stale.evidence.is_empty());
    assert_ne!(selected.snapshot_id, stale.snapshot_id);
}

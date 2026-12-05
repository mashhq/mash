use super::*;

pub(super) fn fixture() -> (tempfile::TempDir, std::path::PathBuf, Connection) {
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
    let value = serde_json::to_value(&first).unwrap();
    assert!(value.get("scope").is_none());
    assert!(value.get("excluded_undated_messages").is_none());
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
fn analytics_subagent_marker_uses_canonical_metadata_and_defaults_legacy() {
    let (_directory, path, connection) = fixture();
    let first = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    assert!(!first.chats[0].is_subagent);
    connection
        .execute(
            "INSERT INTO chat_subagents(chat_id,role) VALUES('chat','worker')",
            [],
        )
        .unwrap();
    let marked =
        snapshot_selected(&path, "local", redaction::Policy::ON, &Selection::default()).unwrap();
    assert!(marked.chats[0].is_subagent);
    assert_ne!(marked.snapshot_id, first.snapshot_id);
    let mut legacy = serde_json::to_value(&marked.chats[0]).unwrap();
    legacy.as_object_mut().unwrap().remove("is_subagent");
    let decoded: Chat = serde_json::from_value(legacy).unwrap();
    assert!(!decoded.is_subagent);
    connection
        .execute("DELETE FROM chat_subagents WHERE chat_id='chat'", [])
        .unwrap();
    assert!(
        !snapshot(&path, "local", redaction::Policy::ON)
            .unwrap()
            .chats[0]
            .is_subagent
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

#[test]
fn analytics_selected_dialogue_preserves_metadata_and_unknown_times() {
    let (_directory, path, connection) = fixture();
    connection.execute_batch("UPDATE chats SET project='mash';
        UPDATE messages SET created_at=100;
        INSERT INTO chats(id,provider,title,source_path) VALUES('empty','codex','Empty','/private/empty');
        INSERT INTO turns(id,chat_id,revision,boundary,closed) VALUES('turn','chat','r1','start',0);
        UPDATE messages SET turn_id='turn';
        INSERT INTO messages(id,chat_id,ordinal,role,content_packed,created_at,turn_id) VALUES
        ('assistant','chat',1,'assistant',silver_pack('explanation'),101,'turn'),
        ('tool','chat',2,'tool',silver_pack('private output'),102,'turn'),
        ('unknown','chat',3,'user',silver_pack('unknown time'),NULL,'turn'),
        ('later','chat',4,'user',silver_pack('later text'),103,'turn');").unwrap();
    let all = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    let selection = Selection {
        text: Text::Dialogue,
        start: Some(100),
        end: Some(103),
        projects: Some(vec!["mash".into()]),
        ..Selection::default()
    };
    let selected = snapshot_selected(&path, "local", redaction::Policy::ON, &selection).unwrap();
    assert_eq!(selected.chats.len(), all.chats.len());
    assert_eq!(selected.turns.len(), all.turns.len());
    assert_eq!(
        selected
            .messages
            .iter()
            .map(|message| message.id.as_str())
            .collect::<Vec<_>>(),
        vec!["assistant", "message", "unknown"]
    );
    assert_ne!(selected.snapshot_id, all.snapshot_id);
    let user =
        snapshot_selected(&path, "local", redaction::Policy::ON, &Selection::default()).unwrap();
    assert_eq!(user.messages.len(), 3);
    assert!(
        user.messages
            .iter()
            .all(|message| message.role == crate::role::Role::User)
    );
    assert_eq!(user.sources[0].revision, all.sources[0].revision);
}

#[test]
fn analytics_selected_references_are_source_scoped_and_values_are_bound() {
    let (_directory, path, connection) = fixture();
    connection.execute_batch("INSERT INTO turns(id,chat_id,revision,boundary,closed) VALUES('turn','chat','r1','start',0); UPDATE messages SET turn_id='turn';").unwrap();
    let all = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    let reference = ChatRef {
        source_id: all.sources[0].id.clone(),
        chat_id: "chat".into(),
    };
    let mut selection = Selection {
        chats: Some(vec![reference.clone()]),
        ..Selection::default()
    };
    assert_eq!(
        snapshot_selected(&path, "local", redaction::Policy::ON, &selection)
            .unwrap()
            .messages
            .len(),
        1
    );
    selection.chats = Some(vec![ChatRef {
        source_id: "other-source".into(),
        ..reference.clone()
    }]);
    assert!(
        snapshot_selected(&path, "local", redaction::Policy::ON, &selection)
            .unwrap()
            .messages
            .is_empty()
    );
    selection.chats = Some(vec![]);
    assert!(
        snapshot_selected(&path, "local", redaction::Policy::ON, &selection)
            .unwrap()
            .messages
            .is_empty()
    );
    selection.chats = None;
    selection.turns = Some(vec![TurnRef {
        source_id: reference.source_id,
        chat_id: reference.chat_id,
        turn_id: "turn".into(),
    }]);
    assert_eq!(
        snapshot_selected(&path, "local", redaction::Policy::ON, &selection)
            .unwrap()
            .messages
            .len(),
        1
    );
    selection.projects = Some(vec!["' OR 1=1 --".into()]);
    assert!(
        snapshot_selected(&path, "local", redaction::Policy::ON, &selection)
            .unwrap()
            .messages
            .is_empty()
    );
    selection.projects = None;
    connection
        .execute(
            "INSERT INTO tombstones(provider,chat_id,forgotten_at) VALUES('codex','chat',1)",
            [],
        )
        .unwrap();
    let forgotten = snapshot_selected(&path, "local", redaction::Policy::ON, &selection).unwrap();
    assert!(forgotten.messages.is_empty());
    assert!(forgotten.chats.is_empty());
}

#[test]
fn analytics_selected_rejects_invalid_scope_and_schema() {
    let (_directory, path, connection) = fixture();
    for selection in [
        Selection {
            chats: Some(vec![]),
            turns: Some(vec![]),
            ..Selection::default()
        },
        Selection {
            start: Some(2),
            end: Some(1),
            ..Selection::default()
        },
        Selection {
            projects: Some(vec!["x".repeat(61 * 1024)]),
            ..Selection::default()
        },
    ] {
        assert!(snapshot_selected(&path, "local", redaction::Policy::ON, &selection).is_err());
    }
    connection
        .pragma_update(None, "user_version", 9999)
        .unwrap();
    assert!(
        snapshot_selected(&path, "local", redaction::Policy::ON, &Selection::default()).is_err()
    );
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        9999
    );
}

#[test]
fn analytics_selected_projects_match_masked_canonical_labels() {
    let (_directory, path, connection) = fixture();
    connection
        .execute("UPDATE chats SET project=?1", ["password=opaqueValue42"])
        .unwrap();
    connection
        .execute(
            "UPDATE messages SET content_packed=silver_pack(?1)",
            ["password=opaqueValue42"],
        )
        .unwrap();
    let all = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    let project = all.chats[0].project.clone().unwrap();
    assert!(!project.contains("opaqueValue42"));
    let selection = Selection {
        projects: Some(vec![project]),
        ..Selection::default()
    };
    let selected = snapshot_selected(&path, "local", redaction::Policy::ON, &selection).unwrap();
    assert_eq!(selected.messages.len(), 1);
    assert!(!selected.messages[0].content.contains("opaqueValue42"));
}

#[test]
fn analytics_selected_seeks_chat_index_and_intersects_metadata_filters() {
    let (_directory, path, connection) = fixture();
    let all = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    let mut selection = Selection {
        sources: Some(vec![all.sources[0].id.clone()]),
        agents: Some(vec![all.chats[0].agent]),
        ..Selection::default()
    };
    let resolved = selection.for_metadata(&all.chats);
    let encoded = serde_json::to_string(&resolved).unwrap();
    let mut statement = connection
        .prepare(&format!(
            "EXPLAIN QUERY PLAN {}",
            super::selection::MESSAGES
        ))
        .unwrap();
    let plan = statement
        .query_map([encoded.as_str(), all.sources[0].id.as_str()], |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(
        plan.iter()
            .any(|step| step.contains("SEARCH m USING INDEX messages_chat")),
        "{plan:?}"
    );
    assert_eq!(
        snapshot_selected(&path, "local", redaction::Policy::ON, &selection)
            .unwrap()
            .messages
            .len(),
        1
    );
    for (sources, agents) in [
        (Some(vec!["another-source".into()]), None),
        (None, Some(vec![])),
    ] {
        selection.sources = sources;
        selection.agents = agents;
        assert!(
            snapshot_selected(&path, "local", redaction::Policy::ON, &selection)
                .unwrap()
                .messages
                .is_empty()
        );
    }
}

#[test]
fn analytics_selected_uses_silver_dialogue_without_decoding_tool_bodies() {
    let (_directory, path, mut connection) = fixture();
    connection.execute_batch(
        "UPDATE messages SET content_packed=silver_pack('question plus tool body'), search_projection='the question';
         INSERT INTO messages(id,chat_id,ordinal,role,content_packed,search_projection)
         VALUES('tool-envelope','chat',2,'user',silver_pack('tool body'), '');
         INSERT INTO messages(id,chat_id,ordinal,role,content_packed)
         VALUES('zztool-direct','chat',3,'tool',silver_pack('tool body'));",
    ).unwrap();
    let full = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    assert_eq!(full.messages[0].content, "question plus tool body");
    assert_eq!(
        full.messages[0].dialogue_text.as_deref(),
        Some("the question")
    );
    assert_eq!(full.messages[1].dialogue_text.as_deref(), Some(""));
    // Neither an empty envelope nor a mixed message needs its packed tool body
    // decoded when an explicit canonical dialogue projection is present.
    connection
        .create_scalar_function(
            "silver_text",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC
                | rusqlite::functions::FunctionFlags::SQLITE_INNOCUOUS,
            |_| -> rusqlite::Result<String> {
                Err(rusqlite::Error::UserFunctionError(
                    "unexpected tool body decode".into(),
                ))
            },
        )
        .unwrap();
    let selected = super::read_transaction(
        &mut connection,
        "local",
        redaction::Policy::ON,
        Some(&Selection::default()),
        None,
        None,
    )
    .unwrap();
    assert_eq!(selected.messages.len(), 1);
    assert_eq!(selected.messages[0].content, "the question");
    assert!(selected.messages[0].dialogue_text.is_none());
}

use super::*;

const TABLES: [Table; 7] = [
    Table::Sources,
    Table::Chats,
    Table::Messages,
    Table::Turns,
    Table::ToolCalls,
    Table::Memories,
    Table::Evidence,
];

#[test]
fn analytics_planned_subsets_match_complete_source_and_scope() {
    let (_directory, path, connection) = tests::fixture();
    connection.execute_batch("UPDATE messages SET created_at=100;
        INSERT INTO chats(id,provider,title) VALUES('empty','codex','Empty');
        INSERT INTO turns(id,chat_id,revision,boundary,closed,created_at,updated_at) VALUES('turn','chat','r1','start',1,1,1000);
        UPDATE messages SET turn_id='turn';
        INSERT INTO messages(id,chat_id,ordinal,role,content_packed,created_at) VALUES
        ('later','chat',1,'user',silver_pack('later text'),200),
        ('undated','chat',2,'user',silver_pack('unknown time'),NULL);").unwrap();
    let activity = crate::tools::Activity::call(Some("shell"), Some("call"), None);
    connection
        .execute(
            "UPDATE messages SET metadata=?1 WHERE id='message'",
            [activity.encode().unwrap()],
        )
        .unwrap();
    insert_memory(&connection);
    for selection in [
        None,
        Some(SnapshotScope {
            end: Some(150),
            ..Default::default()
        }),
    ] {
        let full = match &selection {
            Some(scope) => snapshot_scoped(&path, "local", redaction::Policy::ON, scope),
            None => snapshot(&path, "local", redaction::Policy::ON),
        }
        .unwrap();
        let full_json = serde_json::to_value(&full).unwrap();
        for mask in 0..128 {
            let plan = ReadPlan {
                tables: TABLES
                    .into_iter()
                    .enumerate()
                    .filter(|(index, _)| mask & (1 << index) != 0)
                    .map(|(_, table)| table)
                    .collect(),
                selection: selection.clone(),
            };
            let partial = snapshot_planned(&path, "local", redaction::Policy::ON, &plan).unwrap();
            let partial_json = serde_json::to_value(&partial).unwrap();
            for table in TABLES {
                let name = serde_json::to_value(table).unwrap();
                let name = name.as_str().unwrap();
                if table == Table::Sources || plan.tables.contains(&table) {
                    assert_eq!(
                        partial_json.get(name),
                        full_json.get(name),
                        "{name}, mask {mask}"
                    );
                } else {
                    assert!(
                        partial_json
                            .get(name)
                            .is_none_or(|rows| rows.as_array().unwrap().is_empty()),
                        "{name}, mask {mask}"
                    );
                }
            }
            assert_eq!(
                partial.excluded_undated_messages,
                full.excluded_undated_messages
            );
            assert!(partial.loaded_tables.unwrap().contains(&Table::Sources));
        }
    }
}

#[test]
fn analytics_planned_metadata_does_not_decode_unused_message_bodies() {
    let (_directory, path, connection) = tests::fixture();
    // SQLite evaluates generated NOT NULL columns while writing. Substitute the
    // decoder on this fixture connection to simulate corruption on disk; the
    // public readers open their own connection with the real canonical codec.
    connection
        .create_scalar_function(
            "silver_text",
            1,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8
                | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC
                | rusqlite::functions::FunctionFlags::SQLITE_INNOCUOUS,
            |_| Ok("fixture".to_owned()),
        )
        .unwrap();
    connection
        .execute(
            "UPDATE messages SET content_packed=x'ffffffff',created_at=100",
            [],
        )
        .unwrap();
    assert!(snapshot(&path, "local", redaction::Policy::ON).is_err());
    for selection in [None, Some(SnapshotScope::default())] {
        let planned = snapshot_planned(
            &path,
            "local",
            redaction::Policy::ON,
            &ReadPlan {
                tables: [Table::Chats].into(),
                selection,
            },
        )
        .unwrap();
        assert_eq!(planned.chats.len(), 1);
        assert!(planned.messages.is_empty());
    }
}

#[test]
fn analytics_planned_manifest_is_strict_and_merge_preserves_it() {
    assert!(serde_json::from_str::<ReadPlan>(r#"{"tables":["bronze"]}"#).is_err());
    let (_directory, path, _) = tests::fixture();
    let planned = snapshot_planned(
        &path,
        "local",
        redaction::Policy::ON,
        &ReadPlan {
            tables: [Table::Chats].into(),
            selection: None,
        },
    )
    .unwrap();
    let merged = Snapshot::merge(vec![planned.clone()]).unwrap();
    assert_eq!(merged.loaded_tables, planned.loaded_tables);
    let full = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    assert!(Snapshot::merge(vec![planned, full]).is_err());
}

fn insert_memory(connection: &Connection) {
    let body = serde_json::json!({"statement":"Remember the test","rationale":"","review":"established","details":{"kind":"note","state":"active"},"effective_at":null,"recorded_by":"test"}).to_string();
    connection.execute("INSERT INTO records(id,owner,kind,scope,revision) VALUES('record','owner','note','{}',1)", []).unwrap();
    connection.execute("INSERT INTO record_revisions(record_id,revision,body,recorded_at) VALUES('record',1,?1,1)", [&body]).unwrap();
    connection.execute("INSERT INTO record_evidence(record_id,revision,position,chat_id,message_id,fingerprint,quote) VALUES('record',1,0,'chat','message','fingerprint','hello')", []).unwrap();
}

#[test]
fn analytics_planned_metadata_revision_tracks_forgotten_and_stale_records() {
    let (_directory, path, connection) = tests::fixture();
    insert_memory(&connection);
    let plan = ReadPlan {
        tables: [Table::Chats].into(),
        selection: None,
    };
    let before = snapshot_planned(&path, "local", redaction::Policy::ON, &plan).unwrap();
    connection
        .execute("UPDATE records SET forgotten=1", [])
        .unwrap();
    let forgotten = snapshot_planned(&path, "local", redaction::Policy::ON, &plan).unwrap();
    assert_eq!(before.sources[0].revision, forgotten.sources[0].revision);
    assert_ne!(
        before.sources[0].record_revision,
        forgotten.sources[0].record_revision
    );
    connection
        .execute("UPDATE records SET forgotten=0", [])
        .unwrap();
    connection
        .execute("UPDATE messages SET fingerprint='changed'", [])
        .unwrap();
    let stale = snapshot_planned(&path, "local", redaction::Policy::ON, &plan).unwrap();
    assert_eq!(
        forgotten.sources[0].record_revision,
        stale.sources[0].record_revision
    );
    let full = snapshot(&path, "local", redaction::Policy::ON).unwrap();
    assert_eq!(
        full.sources[0].record_revision,
        stale.sources[0].record_revision
    );
    connection
        .execute(
            "INSERT INTO tombstones(provider,chat_id,forgotten_at) VALUES('codex','chat',1)",
            [],
        )
        .unwrap();
    let deleted = snapshot_planned(&path, "local", redaction::Policy::ON, &plan).unwrap();
    assert!(deleted.chats.is_empty());
    connection
        .pragma_update(None, "user_version", 9999)
        .unwrap();
    assert!(snapshot_planned(&path, "local", redaction::Policy::ON, &plan).is_err());
}

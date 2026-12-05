//! Current VS Code sessions: an empty initial state followed by appended
//! requests, streamed response parts and result metadata.
use super::*;

fn reindex(fixture: &Fixture, database: &Path) -> crate::silver::IndexSummary {
    let mut storage = Storage::open_writer(database).unwrap();
    let summary = index(&mut storage, &fixture.options()).unwrap();
    storage.commit_writer().unwrap();
    summary
}

/// Indexed rows in display order: identity, role, timestamp and content.
fn stored(database: &Path) -> Vec<(String, String, Option<i64>, String)> {
    crate::storage::test_support::connect(database)
        .prepare("SELECT id, role, created_at, content FROM messages ORDER BY ordinal")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn appended_sessions_reindex_without_duplicating_or_reordering_messages() {
    let f = Fixture::remote("file:///work/lockfile");
    let database = f.dir.path().join("index.sqlite3");
    let mut operations = vec![json!({"kind":0,"v":empty_session()})];
    operations.extend(exchange(
        0,
        "request-1",
        "Why does the lock leak?",
        "Unlock on every return.",
        1100,
    ));
    f.write("jsonl", &log(&operations));
    reindex(&f, &database);
    let before = stored(&database);
    assert_eq!(before.len(), 4);

    f.append(&log(&exchange(
        1,
        "request-2",
        "Show the deferred unlock",
        "Use defer.",
        3000,
    )));
    f.catalog(&json!({"chat-session":{"sessionId":"chat-session","title":"New Chat","lastMessageDate":3000}}));
    reindex(&f, &database);
    let after = stored(&database);
    assert_eq!(after.len(), 8);
    assert_eq!(
        after[..4],
        before[..],
        "existing messages keep identity and order"
    );
    assert_eq!(
        after[4..]
            .iter()
            .map(|r| (r.1.as_str(), r.2, r.3.as_str()))
            .collect::<Vec<_>>(),
        [
            ("user", Some(3000), "Show the deferred unlock"),
            ("assistant", Some(3500), "[Thinking] privatereasoning"),
            (
                "assistant",
                Some(3500),
                "Tool: copilot_readFile\nReading lock.go"
            ),
            ("assistant", Some(3500), "Use defer."),
        ]
    );
    let unchanged = reindex(&f, &database);
    assert_eq!(unchanged.changed_messages, 0);
    assert_eq!(stored(&database), after);
}

#[test]
fn torn_or_damaged_lines_keep_the_previous_contribution_until_readable() {
    let f = Fixture::remote("file:///work/lockfile");
    let database = f.dir.path().join("index.sqlite3");
    let mut operations = vec![json!({"kind":0,"v":empty_session()})];
    operations.extend(exchange(
        0,
        "request-1",
        "Why does the lock leak?",
        "Unlock on every return.",
        1100,
    ));
    f.write("jsonl", &log(&operations));
    reindex(&f, &database);
    let indexed = stored(&database);

    // A request still being written, then the same damage between records.
    let next = exchange(
        1,
        "request-2",
        "Show the deferred unlock",
        "Use defer.",
        3000,
    );
    let torn = next[1].to_string();
    f.append(&torn[..torn.len() / 2]);
    for damaged in [false, true] {
        if damaged {
            f.append(&format!("\n{}", log(&next)));
        }
        let summary = reindex(&f, &database);
        assert_eq!(
            (summary.rejected_sources, summary.malformed_records),
            (1, 1)
        );
        let issue = &summary.record_diagnostics.samples[0];
        assert_eq!(issue.line, operations.len() + 1);
        assert!(issue.source.ends_with("chat-session.jsonl"));
        assert_eq!(stored(&database), indexed, "previous messages retained");
    }

    let mut repaired = operations;
    repaired.extend(next);
    f.write("jsonl", &log(&repaired));
    let summary = reindex(&f, &database);
    assert_eq!(summary.rejected_sources, 0);
    let rows = stored(&database);
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[..4], indexed[..]);
}

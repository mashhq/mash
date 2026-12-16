use super::*;

#[test]
fn remote_window_sessions_keep_remote_folders_roles_order_and_completion_times() {
    for (folder, project) in [
        (
            "vscode-remote://ssh-remote%2Bbuild-host/home/ada/scratch/lockfile",
            "/home/ada/scratch/lockfile",
        ),
        (
            "vscode-remote://codespaces%2Bfriendly-space-tribble-1234/workspaces/lockfile",
            "/workspaces/lockfile",
        ),
    ] {
        let f = Fixture::remote(folder);
        let mut operations = vec![json!({"kind":0,"v":empty_session()})];
        operations.extend(exchange(
            0,
            "request-1",
            "hello ?",
            "Hello! How can I help?",
            1100,
        ));
        operations.push(json!({"kind":1,"k":["customTitle"],"v":"Greeting the assistant"}));
        f.write("jsonl", &log(&operations));
        let chat = f.parse().unwrap();
        assert_eq!(chat.project.as_deref(), Some(project), "{folder}");
        assert_eq!(chat.title.as_deref(), Some("Greeting the assistant"));
        assert_eq!(chat.created_at, Some(1000));
        assert_eq!(chat.updated_at, Some(2000));
        let rows = chat.messages.inline();
        assert_eq!(
            rows.iter()
                .map(|r| (r.role.clone(), r.created_at))
                .collect::<Vec<_>>(),
            [
                (Role::User, Some(1100)),
                (Role::Assistant, Some(1600)),
                (Role::Assistant, Some(1600)),
                (Role::Assistant, Some(1600))
            ]
        );
        assert_eq!(rows[0].dialogue_text.as_deref(), Some("hello ?"));
        assert_eq!(rows[1].content, "[Thinking] privatereasoning");
        assert_eq!(rows[2].content, "Tool: copilot_readFile\nReading lock.go");
        assert_eq!(rows[3].content, "Hello! How can I help?");
        assert_eq!(
            rows[3].dialogue_text.as_deref(),
            Some("Hello! How can I help?")
        );
        assert!(
            !rows
                .iter()
                .any(|r| r.content.contains("privateunsentdraft"))
        );
    }
}

#[test]
fn a_session_whose_first_line_is_still_being_written_is_not_an_error() {
    let f = Fixture::remote("file:///work/lockfile");
    f.write("jsonl", r#"{"kind":0,"v":{"version":3,"sessio"#);
    let parsed = parse(&f.sources().unwrap().remove(0)).unwrap();
    assert!(parsed.chat.is_none());
    assert_eq!(parsed.malformed_records, 1);
    assert_eq!(parsed.first_record_issue.unwrap().line, 1);
}

#[test]
fn torn_or_damaged_lines_reject_the_native_snapshot_until_readable() {
    let f = Fixture::remote("file:///work/lockfile");
    let mut operations = vec![json!({"kind":0,"v":empty_session()})];
    operations.extend(exchange(
        0,
        "request-1",
        "Why does the lock leak?",
        "Unlock on every return.",
        1100,
    ));
    f.write("jsonl", &log(&operations));
    let indexed = f.parse().unwrap();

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
        let parsed = parse(&f.sources().unwrap().remove(0)).unwrap();
        assert_eq!((parsed.chat.is_none(), parsed.malformed_records), (true, 1));
        let issue = parsed.first_record_issue.unwrap();
        assert_eq!(issue.line, operations.len() + 1);
    }

    let mut repaired = operations;
    repaired.extend(next);
    f.write("jsonl", &log(&repaired));
    let repaired = f.parse().unwrap();
    let rows = repaired.messages.inline();
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[..4], indexed.messages.inline()[..]);
}

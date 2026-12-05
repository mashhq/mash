use super::*;
fn transcript(path: &Path, rows: &[(&str, Option<&str>, &str)]) {
    let records = rows
        .iter()
        .map(|(uuid, parent, text)| {
            serde_json::json!({
                "type": "user", "sessionId": "copied-thread", "uuid": uuid,
                "parentUuid": parent, "message": {"role": "user", "content": text},
            })
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(path, records).unwrap();
}

fn append_replay(path: &Path, logical: Option<&str>, tail: &str, interrupt: Option<&str>) {
    let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
    writeln!(file).unwrap();
    for (uuid, parent) in [("root", None), ("answer", Some("root"))] {
        writeln!(file, "{}", serde_json::json!({
            "type": "user", "sessionId": "copied-thread", "uuid": uuid,
            "parentUuid": parent, "message": {"role":"user", "content":format!("{uuid} sentinel")},
        })).unwrap();
    }
    if let Some(interrupt) = interrupt {
        writeln!(file, "{interrupt}").unwrap();
    }
    writeln!(file, "{}", serde_json::json!({
        "type":"system", "subtype":"compact_boundary", "uuid":"boundary",
        "sessionId":"copied-thread", "parentUuid":null,
        "logicalParentUuid":logical,
        "compactMetadata":{"preservedSegment":{"headUuid":"answer", "tailUuid":tail, "anchorUuid":"summary"}},
    })).unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({
            "type":"user", "uuid":"summary", "sessionId":"copied-thread", "parentUuid":"boundary",
            "message":{"role":"user", "content":"summary sentinel"},
        })
    )
    .unwrap();
}

fn original(path: &Path) {
    transcript(
        path,
        &[
            ("root", None, "root sentinel"),
            ("omitted", Some("root"), "omitted sentinel"),
            ("answer", Some("omitted"), "answer sentinel"),
            ("tail", Some("answer"), "tail sentinel"),
        ],
    );
}

#[test]
fn claude_replay_accepts_linked_stop_hook_summary_but_rejects_other_interruptions() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.jsonl");
    for (kind, subtype, parent, tail, valid) in [
        ("system", "stop_hook_summary", "answer", "hook", true),
        ("system", "stop_hook_summary", "root", "hook", false),
        ("system", "other", "answer", "hook", false),
        ("attachment", "stop_hook_summary", "answer", "hook", false),
        ("system", "stop_hook_summary", "answer", "wrong", false),
    ] {
        original(&path);
        let hook = serde_json::json!({
            "type":kind,"subtype":subtype,"uuid":"hook","parentUuid":parent,
        });
        append_replay(&path, Some("hook"), tail, Some(&hook.to_string()));
        let parsed = parse_claude(&path);
        if valid {
            assert_eq!(parsed.unwrap().chat.unwrap().messages.len(), 5);
            let rows = fs::read_to_string(&path).unwrap();
            let last = rows.rfind("answer sentinel").unwrap();
            let mut conflict = rows.clone();
            conflict.replace_range(last..last + "answer sentinel".len(), "conflicting sentinel");
            fs::write(&path, conflict).unwrap();
            assert!(
                parse_claude(&path)
                    .err()
                    .unwrap()
                    .error
                    .message
                    .contains("conflicting content or ancestry")
            );
            fs::write(&path, format!("{rows}{{broken\n")).unwrap();
            let malformed = parse_claude(&path).unwrap();
            assert!(malformed.chat.is_none());
            assert_eq!(malformed.malformed_records, 1);
        } else {
            assert!(
                parsed
                    .err()
                    .unwrap()
                    .error
                    .message
                    .contains("conflicting ancestry")
            );
        }
    }
}
#[test]
fn claude_replay_requires_uninterrupted_native_boundary_and_matching_tail() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("current.jsonl");
    for (logical, tail, interrupt) in [
        (None, "tail", None),
        (Some("missing"), "missing", None),
        (Some("tail"), "wrong", None),
        (Some("root"), "root", None),
        (
            Some("tail"),
            "tail",
            Some("{\"type\":\"attachment\",\"uuid\":\"new-event\",\"parentUuid\":\"tail\"}"),
        ),
        (
            Some("tail"),
            "tail",
            Some("{\"type\":\"user\",\"message\":{\"content\":\"unidentified dialogue\"}}"),
        ),
    ] {
        original(&path);
        append_replay(&path, logical, tail, interrupt);
        assert!(
            parse_claude(&path)
                .err()
                .unwrap()
                .error
                .message
                .contains("conflicting ancestry")
        );
    }
    original(&path);
    append_replay(&path, Some("tail"), "tail", Some("{broken"));
    let incomplete = parse_claude(&path).unwrap();
    assert!(
        incomplete.chat.is_none(),
        "corruption cannot prove replay ancestry"
    );
    assert_eq!(incomplete.malformed_records, 1);
    assert_eq!(
        incomplete.first_record_issue.unwrap().category,
        crate::diagnostics::Category::Syntax
    );
    original(&path);
    append_replay(&path, Some("tail"), "tail", None);
    let rows = fs::read_to_string(&path).unwrap();
    // A subtype on an unrelated record is insufficient evidence.
    fs::write(
        &path,
        rows.replace("\"type\":\"system\"", "\"type\":\"attachment\""),
    )
    .unwrap();
    assert!(parse_claude(&path).is_err());
    // A later valid boundary cannot pardon an earlier unrelated conflict.
    transcript(
        &path,
        &[
            ("root", None, "root sentinel"),
            ("omitted", Some("root"), "omitted sentinel"),
            ("answer", Some("omitted"), "answer sentinel"),
            ("answer", None, "answer sentinel"),
            ("tail", Some("answer"), "tail sentinel"),
        ],
    );
    append_replay(&path, Some("tail"), "tail", None);
    assert!(parse_claude(&path).is_err());
}

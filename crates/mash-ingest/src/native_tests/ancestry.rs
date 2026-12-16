use super::*;
use crate::message_context::MessageContext;

#[test]
fn claude_unreferenced_metadata_reparenting_preserves_dialogue() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("native.jsonl");
    transcript(
        &path,
        &[
            ("root", None, "root sentinel"),
            ("child", Some("root"), "child sentinel"),
        ],
    );
    events(
        &path,
        &[("fallback", Some("root")), ("fallback", Some("child"))],
    );
    let parsed = parse_claude(&path).unwrap();
    assert_eq!(parsed.malformed_records, 0);
    let chat = parsed.chat.unwrap();
    let rows = chat.messages.inline();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[1].context,
        MessageContext::Parent {
            id: rows[0].id.clone()
        }
    );
}

#[test]
fn claude_unproven_session_transitions_reject_before_ingestion() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fork.jsonl");
    for parent in [None, Some("unknown"), Some("future")] {
        write_sessions(
            &path,
            &[
                ("original", "root", None),
                ("fork", "tail", parent),
                ("fork", "future", Some("root")),
            ],
        );
        let error = parse_claude(&path).err().unwrap();
        assert!(
            error
                .error
                .message
                .contains("not linked to inherited dialogue")
        );
    }
    let records = fs::read_to_string(&path)
        .unwrap()
        .replace("\"parentUuid\":\"future\",", "");
    fs::write(&path, records).unwrap();
    assert!(parse_claude(&path).is_err());
    write_sessions(
        &path,
        &[
            ("original", "root", None),
            ("fork", "tail", Some("root")),
            ("original", "return", Some("tail")),
        ],
    );
    assert!(
        parse_claude(&path)
            .err()
            .unwrap()
            .error
            .message
            .contains("interleaves")
    );
    write_sessions(
        &path,
        &[("original", "root", None), ("fork", "tail", Some("root"))],
    );
    assert_eq!(parse_claude(&path).unwrap().chat.unwrap().messages.len(), 2);
}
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

fn events(path: &Path, rows: &[(&str, Option<&str>)]) {
    let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
    writeln!(file).unwrap();
    for (uuid, parent) in rows {
        writeln!(
            file,
            "{}",
            serde_json::json!({
                "type": "system", "subtype": "model_refusal_fallback",
                "sessionId": "copied-thread", "uuid": uuid, "parentUuid": parent,
            })
        )
        .unwrap();
    }
}

fn write_sessions(path: &Path, rows: &[(&str, &str, Option<&str>)]) {
    let records = rows
        .iter()
        .map(|(session, uuid, parent)| {
            serde_json::json!({
                "type": "user", "sessionId": session, "uuid": uuid,
                "parentUuid": parent,
                "message": {"role": "user", "content": format!("{uuid} sentinel")},
            })
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(path, records).unwrap();
}

#[test]
fn claude_native_ancestry_resolves_intermediate_events_and_rejects_cycles() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("tree.jsonl");
    transcript(
        &path,
        &[
            ("root", None, "root sentinel"),
            ("child", Some("progress"), "child sentinel"),
        ],
    );
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"\n{\"type\":\"progress\",\"uuid\":\"progress\",\"parentUuid\":\"root\"}\n")
        .unwrap();
    let parsed = parse_claude(&path).unwrap().chat.unwrap();
    assert_eq!(
        parsed.messages.inline()[1].context,
        MessageContext::Parent {
            id: parsed.messages.inline()[0].id.clone()
        }
    );
    transcript(
        &path,
        &[
            ("a", Some("b"), "a sentinel"),
            ("b", Some("a"), "b sentinel"),
        ],
    );
    assert!(parse_claude(&path).is_err());
}
#[test]
fn claude_referenced_metadata_conflicts_and_dialogue_conflicts_still_fail_closed() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("native.jsonl");
    for parent in ["fallback", "relay"] {
        transcript(
            &path,
            &[
                ("root", None, "root sentinel"),
                ("child", Some(parent), "child sentinel"),
            ],
        );
        events(
            &path,
            &[
                ("fallback", Some("root")),
                ("fallback", None),
                ("fallback", Some("root")),
                ("relay", Some("fallback")),
            ],
        );
        let error = parse_claude(&path).err().unwrap();
        assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
        assert!(error.error.message.contains("conflicting ancestry"));
        assert!(error.error.message.contains("fallback"));
    }
    transcript(
        &path,
        &[
            ("root", None, "root sentinel"),
            ("child", Some("root"), "child sentinel"),
            ("child", None, "child sentinel"),
        ],
    );
    assert!(
        parse_claude(&path)
            .err()
            .unwrap()
            .error
            .message
            .contains("conflicting ancestry")
    );
}
#[test]
fn claude_repeated_consistent_metadata_still_bridges_dialogue_ancestry() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("native.jsonl");
    transcript(
        &path,
        &[
            ("root", None, "root sentinel"),
            ("child", Some("fallback"), "child sentinel"),
        ],
    );
    events(
        &path,
        &[("fallback", Some("root")), ("fallback", Some("root"))],
    );
    let chat = parse_claude(&path).unwrap().chat.unwrap();
    assert_eq!(chat.messages.len(), 2);
    assert_eq!(
        chat.messages.inline()[1].context,
        MessageContext::Parent {
            id: chat.messages.inline()[0].id.clone()
        }
    );
}
#[test]
fn claude_nested_forks_resolve_native_metadata_at_each_transition() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("fork.jsonl");
    write_sessions(
        &path,
        &[
            ("original", "root", None),
            ("first-fork", "middle", Some("bridge")),
            ("second-fork", "tail", Some("middle")),
        ],
    );
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"\n{\"type\":\"attachment\",\"uuid\":\"bridge\",\"parentUuid\":\"root\"}\n")
        .unwrap();
    let parsed = parse_claude(&path).unwrap().chat.unwrap();
    assert_eq!(parsed.id, "second-fork");
    assert_eq!(parsed.messages.len(), 3);
    assert_eq!(
        parsed.messages.inline()[1].context,
        MessageContext::Parent {
            id: parsed.messages.inline()[0].id.clone()
        }
    );
    assert_eq!(
        parsed.messages.inline()[2].context,
        MessageContext::Parent {
            id: parsed.messages.inline()[1].id.clone()
        }
    );
}

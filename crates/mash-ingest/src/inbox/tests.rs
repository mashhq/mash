use super::*;

#[test]
fn inbox_reads_the_python_sdk_files_with_stable_namespaced_identities() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("reference");
    let other = directory.path().join("other");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&other).unwrap();
    let fixtures = [
        (
            "snapshot.json",
            include_bytes!("../../../../connector-sdk/tests/fixtures/snapshot.json").as_slice(),
        ),
        (
            "append.jsonl",
            include_bytes!("../../../../connector-sdk/tests/fixtures/append.jsonl").as_slice(),
        ),
    ];
    let mut identities = std::collections::BTreeSet::new();
    for (name, bytes) in fixtures {
        let path = first.join(name);
        std::fs::write(&path, bytes).unwrap();
        let parsed = parse(&path).unwrap().chat.unwrap();
        assert_eq!(parsed.provider, crate::provider::Provider::Custom);
        assert_eq!(
            parsed
                .origin
                .delivery
                .as_ref()
                .unwrap()
                .thread_id
                .as_deref(),
            Some("T1")
        );
        assert_eq!(parsed.messages.len(), 4);
        let rows = parsed.messages.inline();
        assert_eq!(
            rows[0]
                .source
                .as_ref()
                .unwrap()
                .source_message_id
                .as_deref(),
            Some("M1")
        );
        assert_eq!(rows[0].attachments.len(), 1);
        assert!(identities.insert(rows[0].id.clone()));
        assert_eq!(rows[1].context.parent(), Some(rows[0].id.as_str()));
        assert_eq!(rows[3].content, "tool-only needle");
        assert_eq!(rows[3].dialogue(), "");
        assert_eq!(rows[2].tools.tool_calls[0].name.as_deref(), Some("shell"));
        let changed = String::from_utf8(bytes.to_vec())
            .unwrap()
            .replace("\"exporter\":\"reference\"", "\"exporter\":\"other\"");
        let path = other.join(name);
        std::fs::write(&path, changed).unwrap();
        let different = parse(&path).unwrap().chat.unwrap();
        assert_ne!(parsed.id, different.id);
        assert_ne!(rows[0].id, different.messages.inline()[0].id);
    }
}

fn header() -> serde_json::Value {
    serde_json::json!({
        "version": 1,
        "exporter": "reference",
        "chat": {"id": "chat", "title": "Example", "project": null,
                 "repository": null, "created_at": 1, "updated_at": null},
        "coverage": "complete"
    })
}

fn message(id: &str, ordinal: usize) -> serde_json::Value {
    serde_json::json!({
        "id": id, "ordinal": ordinal, "context": {"kind": "linear"},
        "role": "user", "content": "Hello", "dialogue_text": null,
        "created_at": 1
    })
}

#[test]
fn provenance_requires_version_two_and_continuations_are_namespaced() {
    let mut snapshot = serde_json::json!({"header": header(), "messages": [message("a", 0)]});
    snapshot["header"]["chat"]["origin"] = serde_json::json!({
        "platform": "slack", "conversation": "thread", "channel_id": "C1",
        "thread_id": "T1", "continued_from": "older"
    });
    snapshot["messages"][0]["source"] = serde_json::json!({
        "participant": {"id": "U1", "name": "James"}, "source_message_id": "M1"
    });
    let bytes = serde_json::to_vec(&snapshot).unwrap();
    assert!(decode(&bytes, "reference", false).is_err());
    let mut source_only = snapshot.clone();
    source_only["header"]["chat"]
        .as_object_mut()
        .unwrap()
        .remove("origin");
    assert!(
        decode(
            &serde_json::to_vec(&source_only).unwrap(),
            "reference",
            false
        )
        .is_err()
    );
    snapshot["header"]["version"] = 2.into();
    let directory = tempfile::tempdir().unwrap();
    let exporter = directory.path().join("reference");
    std::fs::create_dir(&exporter).unwrap();
    let path = exporter.join("chat.json");
    std::fs::write(&path, serde_json::to_vec(&snapshot).unwrap()).unwrap();
    let parsed = parse(&path).unwrap().chat.unwrap();
    assert_eq!(
        parsed.origin.delivery.unwrap().continued_from.as_deref(),
        Some("custom:reference:older")
    );
    assert_eq!(
        parsed.messages.inline()[0]
            .source
            .as_ref()
            .unwrap()
            .participant
            .as_ref()
            .unwrap()
            .id,
        "U1"
    );
    snapshot["header"]["chat"]["origin"]["continued_from"] = "chat".into();
    assert!(decode(&serde_json::to_vec(&snapshot).unwrap(), "reference", false).is_err());
}

#[test]
fn private_participant_data_is_masked_even_when_dialogue_is_plain() {
    let mut snapshot = serde_json::json!({"header": header(), "messages": [message("a", 0)]});
    snapshot["header"]["version"] = 2.into();
    snapshot["messages"][0]["source"] = serde_json::json!({
        "participant": {"id": "U1", "name": "<private>secret-name</private>"}
    });
    let parsed = decode(&serde_json::to_vec(&snapshot).unwrap(), "reference", false).unwrap();
    let mut message = std::borrow::Cow::Owned(parsed.messages.into_iter().next().unwrap());
    crate::NormalizedMessage::mask_private(&mut message);
    let name = message
        .source
        .as_ref()
        .unwrap()
        .participant
        .as_ref()
        .unwrap()
        .name
        .as_ref()
        .unwrap();
    assert!(!name.contains("secret-name"));
}

fn line(value: &serde_json::Value) -> String {
    format!("{}\n", serde_json::to_string(value).unwrap())
}

#[test]
fn inbox_log_only_publishes_complete_prefixes() {
    let mut start = header();
    start["kind"] = "header".into();
    let initial = line(&start) + &line(&serde_json::json!({"kind": "commit", "messages": 0}));
    let addition = line(&serde_json::json!({"kind": "message", "message": message("a", 0)}))
        + &line(&serde_json::json!({"kind": "commit", "messages": 1}));
    for cut in 0..addition.len() {
        let input = format!("{initial}{}", &addition[..cut]);
        let read = decode(input.as_bytes(), "reference", true).unwrap();
        assert!(read.messages.is_empty(), "cut {cut}");
        assert_eq!(read.committed_bytes, initial.len() as u64);
    }
    let read = decode(format!("{initial}{addition}").as_bytes(), "reference", true).unwrap();
    assert_eq!(read.messages.len(), 1);
    assert_eq!(read.messages[0].id, "a");
}

#[test]
fn inbox_rejects_bad_namespaces_incomplete_coverage_and_invalid_ancestry() {
    let snapshot = serde_json::json!({"header": header(), "messages": [message("a", 0)]});
    assert!(decode(&serde_json::to_vec(&snapshot).unwrap(), "other", false).is_err());
    for changed in [
        "coverage",
        "duplicate",
        "parent",
        "ordinal",
        "role",
        "version",
    ] {
        let mut bad = snapshot.clone();
        match changed {
            "coverage" => bad["header"]["coverage"] = "incomplete".into(),
            "duplicate" => bad["messages"]
                .as_array_mut()
                .unwrap()
                .push(message("a", 1)),
            "parent" => {
                bad["messages"][0]["context"] =
                    serde_json::json!({"kind": "parent", "id": "missing"});
            }
            "ordinal" => bad["messages"][0]["ordinal"] = 1.into(),
            "role" => bad["messages"][0]["role"] = "unknown".into(),
            "version" => bad["header"]["version"] = 3.into(),
            _ => unreachable!(),
        }
        assert!(
            decode(&serde_json::to_vec(&bad).unwrap(), "reference", false).is_err(),
            "{changed}"
        );
    }
}

#[test]
fn inbox_tool_output_cannot_become_searchable_dialogue() {
    let mut tool = message("tool", 0);
    tool["role"] = "tool".into();
    tool["content"] = "private tool output".into();
    tool["dialogue_text"] = "incorrect exporter override".into();
    tool["tools"] = serde_json::json!({"tool_results": [{"call_id": "call"}]});
    let bytes =
        serde_json::to_vec(&serde_json::json!({"header": header(), "messages": [tool]})).unwrap();
    let read = decode(&bytes, "reference", false).unwrap();
    assert_eq!(read.messages[0].content, "private tool output");
    assert_eq!(read.messages[0].dialogue(), "");
}

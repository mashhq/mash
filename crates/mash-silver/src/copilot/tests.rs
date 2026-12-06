use super::*;
use crate::test_support::copilot::*;
use serde_json::json;
use std::io::Write;

mod staging;

#[test]
fn native_log_separates_prose_from_internal_context_and_agent_lanes() {
    for record in fixture() {
        if let Err(error) = serde_json::from_value::<Event>(record.clone()) {
            panic!("invalid typed fixture {record}: {error}");
        }
    }
    let file = tempfile::NamedTempFile::new().unwrap();
    write(file.path(), &fixture());
    let original = std::fs::read(file.path()).unwrap();
    let chat = parse(file.path()).unwrap().chat.unwrap();
    assert_eq!(chat.title.as_deref(), Some("Fix the cBioPortal importer"));
    assert_eq!(chat.project.as_deref(), Some("/work/cbioportal"));
    assert_eq!(chat.repository.as_deref(), Some("team/cbioportal"));
    assert_eq!(chat.messages.len(), 12);
    let canonical = chat
        .messages
        .inline()
        .iter()
        .map(|m| m.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let projection = chat
        .messages
        .inline()
        .iter()
        .map(|m| m.dialogue_text.as_deref().unwrap())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!canonical.contains("deltaduplicatemarker"));
    assert!(!canonical.contains("privatetransformedmarker"));
    assert!(!canonical.contains("shortresultmarker"));
    for marker in [
        "privatereasoningmarker",
        "privatetoolmarker",
        "privateoutputmarker",
        "privateskillmarker",
        "privateautopilotmarker",
        "privatesubagentrequest",
        "privatesubagentanswer",
        "privatelegacysubagent",
        "privatecompactionmarker",
    ] {
        assert!(canonical.contains(marker), "{marker}");
        assert!(!projection.contains(marker), "{marker}");
    }
    assert!(projection.contains("cBioPortal"));
    assert!(projection.contains("Validate mutation metadata"));
    assert_eq!(chat.messages.inline()[7].context, MessageContext::Root);
    assert_eq!(
        chat.messages.inline()[8].context,
        MessageContext::Parent {
            id: chat.messages.inline()[7].id.clone()
        }
    );
    assert_eq!(chat.messages.inline()[9].context, MessageContext::Root);
    assert_eq!(
        chat.messages.inline()[10].context,
        MessageContext::Parent {
            id: chat.messages.inline()[6].id.clone()
        }
    );
    assert_eq!(std::fs::read(file.path()).unwrap(), original);
    let repeated = parse(file.path()).unwrap().chat.unwrap();
    assert_eq!(
        chat.messages
            .inline()
            .iter()
            .map(|m| &m.id)
            .collect::<Vec<_>>(),
        repeated
            .messages
            .inline()
            .iter()
            .map(|m| &m.id)
            .collect::<Vec<_>>()
    );
    let mut fork = fixture();
    fork[0] = header("forked-session");
    write(file.path(), &fork);
    let forked = parse(file.path()).unwrap().chat.unwrap();
    assert_ne!(chat.id, forked.id);
    assert_ne!(chat.messages.inline()[0].id, forked.messages.inline()[0].id);
}

#[test]
fn assistant_events_split_reasoning_replies_and_tool_calls() {
    let file = tempfile::NamedTempFile::new().unwrap();
    write(file.path(), &fixture());
    let chat = parse(file.path()).unwrap().chat.unwrap();
    // Reasoning, the reply and the tool request are separate messages, and
    // the tool call and its output carry the same call identity.
    let inline = chat.messages.inline();
    assert_eq!(inline[1].role, Role::Assistant);
    assert_eq!(inline[1].content, "[Thinking] privatereasoningmarker");
    assert!(inline[1].tools.is_empty());
    assert_eq!(
        inline[2].content,
        "Validate mutation metadata before importing."
    );
    assert!(inline[2].tools.is_empty());
    assert_eq!(inline[3].role, Role::Assistant);
    assert_eq!(inline[3].tools.tool_calls.len(), 1);
    assert_eq!(
        inline[3].tools.tool_calls[0].name.as_deref(),
        Some("read_file")
    );
    assert_eq!(
        inline[3].tools.tool_calls[0].call_id.as_deref(),
        Some("call")
    );
    assert_eq!(inline[4].role, Role::Tool);
    assert_eq!(
        inline[4].tools.tool_results[0].call_id.as_deref(),
        Some("call")
    );
    assert_eq!(inline[4].tools.tool_results[0].is_error, Some(false));
    // The execution start repeats the request, so it adds no message.
    assert_eq!(
        inline
            .iter()
            .filter(|m| m.content.contains("privatetoolmarker"))
            .count(),
        1
    );
}

#[test]
fn clear_starts_a_new_context_chain_and_bad_native_envelopes_fail_closed() {
    let file = tempfile::NamedTempFile::new().unwrap();
    for invalid in [
        record("request", "user.message", json!({"content":"duplicate"})),
        record("bad", "user.message", json!({"content":42})),
        {
            let mut r = record("bad", "user.message", json!({"content":"bad time"}));
            r["timestamp"] = "bad".into();
            r
        },
        {
            let mut r = record("bad", "user.message", json!({"content":"self"}));
            r["parentId"] = "bad".into();
            r
        },
        header("second-header"),
    ] {
        let mut records = fixture();
        records.push(invalid);
        write(file.path(), &records);
        assert!(parse(file.path()).is_err());
    }
    for version in [0, 2] {
        let mut h = header("session");
        h["data"]["version"] = version.into();
        write(file.path(), &[h]);
        assert!(parse(file.path()).is_err());
    }
    write(file.path(), &fixture()[1..]);
    assert!(parse(file.path()).is_err());
    let mut valid = fixture();
    valid.push(record(
        "clear",
        "session.context_cleared",
        json!({"messagesCleared":10}),
    ));
    valid.push(record(
        "fresh",
        "user.message",
        json!({"content":"New independent question"}),
    ));
    write(file.path(), &valid);
    let parsed = parse(file.path()).unwrap().chat.unwrap();
    assert_eq!(
        parsed.messages.inline().last().unwrap().context,
        MessageContext::Root
    );
    assert_eq!(
        parsed.messages.inline()[0].dialogue_text.as_deref(),
        Some("Fix the cBioPortal importer")
    );
    write(file.path(), &[header("empty-session")]);
    assert!(
        parse(file.path())
            .unwrap()
            .chat
            .unwrap()
            .messages
            .is_empty()
    );
}

#[test]
fn settled_workspace_and_complete_chunks_ignore_preliminary_and_ephemeral_events() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut h = header("settled");
    h["data"]["context"]["pendingGitContext"] = true.into();
    let mut ephemeral = record(
        "ephemeral",
        "assistant.message",
        json!({"messageId":"temporary","content":"temporarymarker"}),
    );
    ephemeral["ephemeral"] = true.into();
    write(
        file.path(),
        &[
            h,
            record(
                "pending",
                "session.context_changed",
                json!({"cwd":"/pending","pendingGitContext":true}),
            ),
            record(
                "settled",
                "session.context_changed",
                json!({"cwd":"/settled","repository":"team/settled"}),
            ),
            record(
                "resumed",
                "session.resume",
                json!({"context":{"cwd":"/other","repository":"team/other"}}),
            ),
            record(
                "request",
                "user.message",
                json!({"content":"Explain the importer"}),
            ),
            record(
                "first",
                "assistant.message",
                json!({"messageId":"first","apiCallId":"same-call","chunkIndex":0,"chunkCount":2,"content":"First complete chunk."}),
            ),
            ephemeral,
            record(
                "second",
                "assistant.message",
                json!({"messageId":"second","apiCallId":"same-call","chunkIndex":1,"chunkCount":2,"content":"Second complete chunk."}),
            ),
        ],
    );
    let parsed = parse(file.path()).unwrap().chat.unwrap();
    assert_eq!(parsed.project.as_deref(), Some("/settled"));
    assert_eq!(parsed.repository.as_deref(), Some("team/settled"));
    assert_eq!(parsed.messages.len(), 3);
    assert_eq!(parsed.messages.inline()[1].content, "First complete chunk.");
    assert_eq!(
        parsed.messages.inline()[2].content,
        "Second complete chunk."
    );
    assert_eq!(
        parsed.messages.inline()[2].context,
        MessageContext::Parent {
            id: parsed.messages.inline()[1].id.clone()
        }
    );
}

#[test]
fn torn_event_lines_reject_the_snapshot_instead_of_failing_the_index() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let complete = fixture();
    assert!(parse(file.path()).is_err(), "an empty file has no header");
    for (records, tail, line) in [
        (&complete[..0], r#"{"type":"session.st"#, 1),
        (
            &complete[..],
            r#"{"id":"late","type":"assistant.mess"#,
            complete.len() + 1,
        ),
    ] {
        write(file.path(), records);
        std::fs::OpenOptions::new()
            .append(true)
            .open(file.path())
            .unwrap()
            .write_all(tail.as_bytes())
            .unwrap();
        let parsed = parse(file.path()).unwrap();
        assert!(parsed.chat.is_none());
        assert_eq!(parsed.malformed_records, 1);
        assert_eq!(parsed.first_record_issue.unwrap().line, line);
    }
    // Damage between records is counted once; later records are not applied.
    let mut damaged = complete[..2].to_vec();
    damaged.push(json!("placeholder"));
    damaged.extend_from_slice(&complete[2..]);
    write(file.path(), &damaged);
    let text =
        std::fs::read_to_string(file.path())
            .unwrap()
            .replacen("\"placeholder\"", "{\"type\":", 1);
    std::fs::write(file.path(), text).unwrap();
    let parsed = parse(file.path()).unwrap();
    assert!(parsed.chat.is_none());
    assert_eq!(parsed.malformed_records, 1);
    assert_eq!(parsed.first_record_issue.unwrap().line, 3);
    write(file.path(), &complete);
    assert!(parse(file.path()).unwrap().chat.is_some());
}

mod identities;

#[test]
fn recursive_discovery_ignores_non_history_copilot_jsonl_files() {
    let directory = tempfile::tempdir().unwrap();
    let history = directory.path().join("events.jsonl");
    write(&history, &fixture());
    std::fs::write(directory.path().join("requests.jsonl"), "not a session").unwrap();
    let sources = crate::discovery::discover_history_files(
        Provider::Copilot,
        &[directory.path().into()],
        true,
    )
    .unwrap();
    assert_eq!(sources.sources.len(), 1);
    assert_eq!(sources.sources[0].identity.path, history);
}

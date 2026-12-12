//! Provider-shaped fixtures for preserved analytical metadata.
use crate::{NormalizedMessage, ParsedFile, parsers, tools};

#[test]
fn canonical_codex_envelope_recovers_measurements_without_provider_files() {
    let canonical = r#"{"type":"commandExecution","durationMs":0,"status":"completed"}"#;
    let mut activity = tools::Activity::call(Some("recorded-shell"), Some("call"), None);
    assert_eq!(
        crate::codex_store::items::restore_execution(canonical, &mut activity)
            .map(|restored| restored.kind),
        Some("commandExecution")
    );
    assert_eq!(
        activity.tool_calls[0].name.as_deref(),
        Some("recorded-shell")
    );
    assert_eq!(
        activity.tool_calls[0]
            .execution
            .as_ref()
            .unwrap()
            .duration_ms,
        Some(0)
    );
    assert_eq!(
        activity.tool_calls[0]
            .execution
            .as_ref()
            .unwrap()
            .duration_source,
        Some(tools::DurationSource::Provider)
    );
    activity.tool_calls[0].execution = Some(tools::Execution::provider(None, Some(17)));
    crate::codex_store::items::restore_execution(canonical, &mut activity);
    assert_eq!(
        activity.tool_calls[0]
            .execution
            .as_ref()
            .unwrap()
            .duration_ms,
        Some(17)
    );
    let mut dialogue = tools::Activity::default();
    assert_eq!(
        crate::codex_store::items::restore_execution(canonical, &mut dialogue),
        None
    );
    assert!(dialogue.is_empty());
    let mut multiple = tools::Activity::call(None, Some("a"), None);
    multiple.extend(tools::Activity::call(None, Some("b"), None));
    assert_eq!(
        crate::codex_store::items::restore_execution(canonical, &mut multiple),
        None
    );
    assert!(
        multiple
            .tool_calls
            .iter()
            .all(|call| call.execution.is_none())
    );
}

fn messages(parsed: ParsedFile) -> Vec<NormalizedMessage> {
    parsed
        .chat
        .unwrap()
        .messages
        .into_rows()
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn claude_response_model_is_observed_and_synthetic_models_stay_unknown() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), concat!(
        "{\"type\":\"assistant\",\"sessionId\":\"s\",\"uuid\":\"a\",\"message\":{\"role\":\"assistant\",\"model\":\"claude-example\",\"content\":\"answer\"}}\n",
        "{\"type\":\"assistant\",\"sessionId\":\"s\",\"uuid\":\"b\",\"message\":{\"role\":\"assistant\",\"model\":\"<synthetic>\",\"content\":\"interrupted\"}}\n"
    )).unwrap();
    let rows = messages(parsers::parse_claude(file.path()).unwrap());
    assert_eq!(
        rows[0].tools.model,
        tools::ModelAttribution::observed(Some("claude-example"))
    );
    assert_eq!(rows[1].tools.model, None);
}

#[test]
fn codex_turn_context_model_is_requested_and_does_not_leak_past_completion() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), concat!(
        "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\",\"turn_id\":\"t\"}}\n",
        "{\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-example\",\"turn_id\":\"t\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":\"answer\"}}\n",
        "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\",\"turn_id\":\"t\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"assistant\",\"content\":\"another answer\"}}\n"
    )).unwrap();
    let rows = messages(parsers::parse_codex(file.path()).unwrap());
    assert_eq!(
        rows[0].tools.model,
        tools::ModelAttribution::requested(Some("gpt-example"))
    );
    assert_eq!(rows[1].tools.model, None);
}

#[test]
fn codex_completed_item_keeps_explicit_zero_timing() {
    let item: crate::codex_store::items::Item = serde_json::from_str(
        r#"{"id":"call","type":"mcpToolCall","tool":"view","server":"mash","status":"completed","durationMs":0}"#
    ).unwrap();
    let text = item.normalize().unwrap().unwrap();
    let timing = text.tools.tool_calls[0].execution.as_ref().unwrap();
    assert_eq!(timing.duration_ms, Some(0));
    assert_eq!(
        timing.duration_source,
        Some(tools::DurationSource::Provider)
    );
    assert_eq!(timing.started_at_ms, None);
    assert_eq!(text.dialogue, "");
    assert!(text.canonical.contains("durationMs"));
    text.tools.validate().unwrap();
}

#[test]
fn copilot_response_model_is_recorded_without_using_session_defaults() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), concat!(
        "{\"id\":\"start\",\"parentId\":null,\"timestamp\":\"2026-11-01T10:00:00Z\",\"type\":\"session.start\",\"data\":{\"sessionId\":\"s\",\"version\":1,\"startTime\":\"2026-11-01T10:00:00Z\",\"selectedModel\":\"selected\"}}\n",
        "{\"id\":\"a\",\"parentId\":\"start\",\"timestamp\":\"2026-11-01T10:00:01Z\",\"type\":\"assistant.message\",\"data\":{\"content\":\"first\",\"model\":\"observed\"}}\n",
        "{\"id\":\"b\",\"parentId\":\"a\",\"timestamp\":\"2026-11-01T10:00:02Z\",\"type\":\"assistant.message\",\"data\":{\"content\":\"second\"}}\n"
    )).unwrap();
    let rows = messages(crate::copilot::parse(file.path()).unwrap());
    assert_eq!(
        rows[0].tools.model,
        tools::ModelAttribution::observed(Some("observed"))
    );
    assert_eq!(rows[1].tools.model, None);
}

#[test]
fn copilot_execution_timing_uses_explicit_start_even_when_request_was_shown() {
    let file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(file.path(), concat!(
        "{\"id\":\"s\",\"parentId\":null,\"timestamp\":\"2026-11-01T10:00:00Z\",\"type\":\"session.start\",\"data\":{\"sessionId\":\"s\",\"version\":1,\"startTime\":\"2026-11-01T10:00:00Z\"}}\n",
        "{\"id\":\"a\",\"parentId\":\"s\",\"timestamp\":\"2026-11-01T10:00:01Z\",\"type\":\"assistant.message\",\"data\":{\"content\":\"running\",\"toolRequests\":[{\"toolCallId\":\"call\",\"name\":\"shell\"}]}}\n",
        "{\"id\":\"start\",\"parentId\":\"a\",\"timestamp\":\"2026-11-01T10:00:05.100Z\",\"type\":\"tool.execution_start\",\"data\":{\"toolCallId\":\"call\",\"toolName\":\"shell\"}}\n",
        "{\"id\":\"end\",\"parentId\":\"start\",\"timestamp\":\"2026-11-01T10:00:05.125Z\",\"type\":\"tool.execution_complete\",\"data\":{\"toolCallId\":\"call\",\"success\":true,\"result\":{\"content\":\"done\"}}}\n",
        "{\"id\":\"orphan\",\"parentId\":\"end\",\"timestamp\":\"2026-11-01T10:00:10Z\",\"type\":\"tool.execution_complete\",\"data\":{\"toolCallId\":\"other\",\"success\":false,\"result\":{\"content\":\"missing start\"}}}\n"
    )).unwrap();
    let rows = messages(crate::copilot::parse(file.path()).unwrap());
    let results: Vec<_> = rows
        .iter()
        .flat_map(|message| &message.tools.tool_results)
        .collect();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].execution.as_ref().unwrap().duration_ms, Some(25));
    assert_eq!(results[1].execution.as_ref().unwrap().duration_ms, None);
    assert!(
        results[1]
            .execution
            .as_ref()
            .unwrap()
            .completed_at_ms
            .is_some()
    );
}

#[test]
fn opencode_current_and_legacy_models_and_tool_boundaries_are_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("opencode.db");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE project(id TEXT,worktree TEXT,vcs TEXT);
        CREATE TABLE session(id TEXT,project_id TEXT,title TEXT,directory TEXT,time_created INTEGER,time_updated INTEGER);
        CREATE TABLE session_message(id TEXT,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,data TEXT);
        CREATE TABLE message(id TEXT,session_id TEXT,time_created INTEGER,data TEXT);
        CREATE TABLE part(id TEXT,message_id TEXT,session_id TEXT,data TEXT);
        INSERT INTO project VALUES('p','/project','git');
        INSERT INTO session VALUES('current','p','Current','/project',1000,2000);
        INSERT INTO session VALUES('legacy','p','Legacy','/project',1000,2000);
        INSERT INTO session_message VALUES('a','current','assistant',1,1000,'{\"model\":{\"id\":\"current-model\"},\"content\":[{\"type\":\"text\",\"text\":\"answer\"},{\"type\":\"tool\",\"id\":\"call\",\"name\":\"shell\",\"time\":{\"ran\":1000,\"completed\":1025},\"state\":{\"status\":\"completed\",\"output\":\"done\"}}]}');
        INSERT INTO message VALUES('b','legacy',1000,'{\"role\":\"assistant\",\"modelID\":\"legacy-model\"}');
        INSERT INTO part VALUES('p','b','legacy','{\"type\":\"tool\",\"callID\":\"call\",\"tool\":\"shell\",\"state\":{\"status\":\"error\",\"error\":\"failed\",\"time\":{\"start\":1000,\"end\":1050}}}');").unwrap();
    for (session, model, expected_duration) in [
        ("current", "current-model", 25),
        ("legacy", "legacy-model", 50),
    ] {
        let rows = messages(
            crate::opencode::parse(&crate::SourceIdentity {
                path: path.clone(),
                session: Some(session.into()),
            })
            .unwrap(),
        );
        for row in rows
            .iter()
            .filter(|row| row.role == crate::role::Role::Assistant)
        {
            assert_eq!(
                row.tools.model,
                tools::ModelAttribution::observed(Some(model))
            );
        }
        let call = rows
            .iter()
            .flat_map(|row| &row.tools.tool_calls)
            .next()
            .unwrap();
        assert_eq!(
            call.execution.as_ref().unwrap().duration_ms,
            Some(expected_duration)
        );
        assert_eq!(
            call.execution.as_ref().unwrap().duration_source,
            Some(tools::DurationSource::ExecutionBoundaries)
        );
    }
}

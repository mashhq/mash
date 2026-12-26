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

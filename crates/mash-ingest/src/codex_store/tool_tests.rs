//! Tool names from every Codex thread-store tool item, in the store's own JSON.
use super::*;
use crate::test_support::codex_store::fixture;
use crate::tools::Activity;

/// One made-up item of each tool shape, as `thread_items.item_json` holds it.
fn items() -> Vec<serde_json::Value> {
    vec![
        serde_json::json!({"type":"commandExecution","id":"call-shell","pluginId":null,"scriptPath":null,
            "command":"ls fixtures","cwd":"/repo","processId":"41","source":"agent","status":"completed",
            "commandActions":[{"type":"listFiles","command":"ls fixtures","path":"fixtures"}],
            "aggregatedOutput":"example.jsonl\n","exitCode":0,"durationMs":12}),
        serde_json::json!({"type":"fileChange","id":"call-patch","status":"completed",
            "changes":[{"path":"/repo/example.rs","kind":{"type":"update","move_path":null},"diff":"@@ -1 +1 @@\n-old\n+new\n"}]}),
        serde_json::json!({"type":"mcpToolCall","id":"call-mcp","server":"mash","tool":"search","status":"completed",
            "arguments":{"query":"importer"},"appContext":null,"mcpAppUi":null,"pluginId":null,"readOnlyHint":true,
            "result":{"content":[{"type":"text","text":"no matches"}],"structuredContent":null,"_meta":null},
            "error":null,"durationMs":40}),
        serde_json::json!({"type":"dynamicToolCall","id":"call-dynamic","namespace":"codex_app","tool":"list_artifacts",
            "arguments":{},"status":"completed","contentItems":[{"type":"inputText","text":"none"}],"success":true,"durationMs":3}),
        serde_json::json!({"type":"collabAgentToolCall","id":"call-agent","tool":"wait","status":"completed",
            "senderThreadId":"alpha","receiverThreadIds":[],"prompt":null,"model":null,"reasoningEffort":null,"agentsStates":{}}),
        serde_json::json!({"type":"webSearch","id":"call-web","query":"example query",
            "action":{"type":"openPage","url":"https://example.test/"},"results":[]}),
        serde_json::json!({"type":"imageGeneration","id":"call-image","status":"completed","revisedPrompt":"a small diagram",
            "result":"","transparentBackground":false,"failure":null,"savedPath":"/repo/diagram.png"}),
    ]
}

const NAMES: [&str; 7] = [
    "commandExecution",
    "fileChange",
    "search",
    "list_artifacts",
    "wait",
    "webSearch",
    "imageGeneration",
];

#[test]
fn codex_paginated_tool_items_are_named_by_their_tool_or_their_own_type() {
    let directory = tempfile::tempdir().unwrap();
    let (path, history, _state) = fixture(directory.path());
    history.execute("DELETE FROM thread_items", []).unwrap();
    for (ordinal, item) in items().iter().enumerate() {
        history
            .execute(
                "INSERT INTO thread_items VALUES('alpha','turn',?1,?2,2000,?3)",
                rusqlite::params![
                    item["id"].as_str().unwrap(),
                    i64::try_from(ordinal).unwrap(),
                    item.to_string()
                ],
            )
            .unwrap();
    }
    let source = sources(vec![HistorySource::file(&path)]).unwrap().remove(0);
    let messages = parse(&source.identity).unwrap().chat.unwrap().messages;
    let calls = messages
        .inline()
        .iter()
        .map(|message| {
            let [call] = message.tools.tool_calls.as_slice() else {
                panic!("one call per tool item");
            };
            (call.name.clone().unwrap(), call.call_id.clone().unwrap())
        })
        .collect::<Vec<_>>();
    let expected = NAMES
        .iter()
        .zip(items())
        .map(|(name, value)| ((*name).to_owned(), value["id"].as_str().unwrap().to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(calls, expected);
}

/// Chats stored before tool items were named keep a nameless call; the stored
/// envelope names it again when the service derives tool activity.
#[test]
fn stored_codex_tool_envelopes_restore_their_names_and_kinds() {
    for (value, name) in items().into_iter().zip(NAMES) {
        let canonical = item(&value).normalize().unwrap().unwrap().canonical;
        let mut stored = Activity::call(None, value["id"].as_str(), None);
        let restored = items::restore_execution(&canonical, &mut stored).unwrap();
        assert_eq!(restored.kind, value["type"].as_str().unwrap());
        assert_eq!(restored.result_name, None);
        assert_eq!(stored.tool_calls[0].name.as_deref(), Some(name));
    }
    // A name already recorded is never replaced.
    let canonical = r#"{"type":"commandExecution","status":"completed"}"#;
    let mut recorded = Activity::call(Some("shell"), Some("call"), None);
    items::restore_execution(canonical, &mut recorded).unwrap();
    assert_eq!(recorded.tool_calls[0].name.as_deref(), Some("shell"));
}

/// Publication masks credentials in the stored envelope; the envelope still
/// names its kind, tool and execution afterwards.
#[test]
fn masked_codex_tool_envelopes_still_restore_their_names_and_kinds() {
    let output = "curl -d \"token=s3cr3tv4lue\" x\nexport password=\"s3cr3tv4lue";
    for (mut value, name) in items().into_iter().zip(NAMES) {
        value["aggregatedOutput"] = output.into();
        let canonical = item(&value).normalize().unwrap().unwrap().canonical;
        let masked = crate::redaction::text(&canonical);
        assert!(!masked.contains("s3cr3tv4lue"));
        let (mut plain, mut stored) = (
            Activity::call(None, value["id"].as_str(), None),
            Activity::call(None, value["id"].as_str(), None),
        );
        let expected = items::restore_execution(&canonical, &mut plain).unwrap();
        assert_eq!(
            items::restore_execution(&masked, &mut stored),
            Some(expected)
        );
        assert_eq!(stored.tool_calls[0].name.as_deref(), Some(name));
        assert_eq!(
            stored.tool_calls[0].execution,
            plain.tool_calls[0].execution
        );
    }
}

#[test]
fn codex_function_call_output_names_its_tool_beside_the_result() {
    let value = serde_json::json!({"type":"functionCallOutput","id":"call-output",
        "name":"list_artifacts","namespace":"codex_app","output":"none"});
    let text = item(&value).normalize().unwrap().unwrap();
    assert_eq!(text.tools.tool_calls, []);
    let mut stored = text.tools;
    let restored = items::restore_execution(&text.canonical, &mut stored).unwrap();
    assert_eq!(restored.kind, "functionCallOutput");
    assert_eq!(restored.result_name.as_deref(), Some("list_artifacts"));
}

fn item(value: &serde_json::Value) -> items::Item {
    serde_json::from_value(value.clone()).unwrap()
}

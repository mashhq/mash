use super::service::Fixture;
use mash_model::provider::Provider;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn service_view_returns_structured_tool_calls_and_results() {
    let fixture = Fixture::new().await;
    let provider = fixture.path().join("provider");
    std::fs::create_dir(&provider).unwrap();
    std::fs::write(
        provider.join("tools.jsonl"),
        include_str!("../../fixtures/claude-native-tools-2.1.296.jsonl"),
    )
    .unwrap();
    fixture.provider(Provider::ClaudeCode, &provider);
    fixture.json(&["index"]);
    let found = fixture.json(&["search", "Checking both", "--unit", "messages"]);
    let id = found["results"][0]["id"].as_str().unwrap().to_owned();
    let view = fixture.json(&["view", &id, "--context", "2"]);
    let messages = view["messages"].as_array().unwrap();
    let activity = messages
        .iter()
        .filter_map(|message| message.get("tools").cloned())
        .collect::<Vec<_>>();
    assert_eq!(activity.len(), 3, "{view}");
    assert_eq!(
        activity[0]["tool_calls"][0],
        serde_json::json!({"name": "Bash", "call_id": "toolu_01A", "input": {"command": "ls fixtures", "description": "List fixtures"}})
    );
    assert_eq!(activity[0]["tool_calls"][1]["name"], "mcp__mash__search");
    assert_eq!(
        activity[1]["tool_results"],
        serde_json::json!([{"call_id": "toolu_01A", "is_error": false}, {"call_id": "toolu_01B", "is_error": true}])
    );
    assert_eq!(
        activity[2]["tool_results"],
        serde_json::json!([{"call_id": "toolu_01C"}])
    );
    // Messages without tool activity omit the field.
    assert!(
        messages
            .iter()
            .any(|message| message.get("tools").is_none())
    );
    fixture.cleanup().await;
}

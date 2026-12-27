use super::*;

fn assert_filter_schema(tools: &[rmcp::model::Tool]) {
    let search = tools.iter().find(|tool| tool.name == "search").unwrap();
    // Advanced arguments are accepted but not shown to a model, and nothing
    // in the schema refers to itself.
    for hidden in [
        "filter",
        "fusion",
        "ranking",
        "vector_search",
        "shared_vector_search",
    ] {
        assert!(search.input_schema["properties"].get(hidden).is_none());
    }
    assert!(
        !serde_json::to_string(&search.input_schema)
            .unwrap()
            .contains("Filter")
    );
    for field in ["provider", "chat", "node", "role", "project", "repository"] {
        assert_eq!(search.input_schema["properties"][field]["type"], "array");
    }
    let properties = &search.input_schema["properties"];
    assert_eq!(properties["limit"]["minimum"], 1);
    assert_eq!(properties["limit"]["maximum"], 200);
    assert_eq!(properties["offset"]["minimum"], 0);
    assert_eq!(properties["offset"]["maximum"], 199);
    // Defaults come from the current node configuration, not a frozen SDK value.
    let unit = &search.input_schema["properties"]["unit"];
    assert!(unit.get("default").is_none());
    assert!(
        !search.input_schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .any(|field| field == "unit"
                || field == "limit"
                || field == "fusion"
                || field == "diagnostics")
    );
    let schema = serde_json::to_string(&search.input_schema).unwrap();
    assert!(schema.contains("\"chats\"") && schema.contains("\"messages\""));
    assert!(!schema.contains("rank_constant") && !schema.contains("ef_runtime"));
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "exercise a complete SDK session including explicit index readiness"
)]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn sdk_handshake_discovery_calls_and_errors_share_cli_contract() {
    let dir = tempfile::tempdir().expect("temp");
    let backend = mash_server::test_support::Service::start(dir.path()).await;
    let config = dir.path().join("config.toml");
    std::fs::write(&config, backend.configuration()).expect("config");
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(dir.path().join("models")),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let write_gate = server.gate.clone();
    let model_work = server.model_work.clone();
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let server = tokio::spawn(async move { server.serve(server_io).await.expect("server") });
    let client = ().serve(client_io).await.expect("SDK client initialization");
    let server = server.await.expect("server task");
    let tools = client.list_all_tools().await.expect("tools/list");
    assert_filter_schema(&tools);
    let advanced = Mash::offering(Offered::All, true).list_all();
    let analytics = advanced
        .iter()
        .find(|tool| tool.name == "query_analytics")
        .unwrap();
    assert!(analytics.input_schema["properties"].get("sql").is_some());
    assert!(analytics.input_schema["properties"].get("nodes").is_some());
    assert!(
        analytics.input_schema["properties"]
            .get("selection")
            .is_some()
    );
    assert!(analytics.input_schema["properties"].get("scope").is_none());
    let builder = tools
        .iter()
        .find(|tool| tool.name == "query_analytics_builder")
        .unwrap();
    assert!(builder.input_schema["properties"].get("request").is_some());
    assert!(builder.input_schema["properties"].get("chart").is_some());
    let schema = serde_json::to_string(&builder.input_schema).unwrap();
    for field in [
        "measures",
        "aggregates",
        "selection",
        "group_by",
        "having",
        "calculations",
        "evidence",
    ] {
        assert!(schema.contains(&format!("\"{field}\"")), "{field}");
    }
    let analysis = tools
        .iter()
        .find(|tool| tool.name == "analyze_history")
        .unwrap();
    let alternatives = analysis
        .input_schema
        .get("anyOf")
        .and_then(serde_json::Value::as_array)
        .unwrap();
    assert_eq!(alternatives.len(), 2);
    let analysis_schema = serde_json::to_string(&analysis.input_schema).unwrap();
    for field in [
        "request",
        "controls",
        "focus",
        "categories",
        "qualification",
        "exclude_subagents",
        "timeline",
        "min_share",
        "project_timeline",
    ] {
        assert!(analysis_schema.contains(&format!("\"{field}\"")));
    }
    let threads = tools.iter().find(|tool| tool.name == "list_chats").unwrap();
    let properties = &threads.input_schema["properties"];
    assert_eq!(properties["limit"]["minimum"], 1);
    assert_eq!(properties["limit"]["maximum"], 100);
    assert_eq!(properties["offset"]["maximum"], 10_000);
    let mut names = tools
        .iter()
        .map(|tool| tool.name.as_ref())
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "analyze_history",
            "ask_mashy",
            "compare_periods",
            "decision_follow_through",
            "decision_history",
            "describe_analytics_builder",
            "doctor",
            "explain_failure",
            "explore_links",
            "export_history",
            "extract_records",
            "find_record_matches",
            "forget",
            "get_attachment",
            "get_extraction_checkpoint",
            "get_record",
            "get_record_capture",
            "help",
            "import_history",
            "index",
            "insights_activity_chart",
            "inspect_analytics_query",
            "list_attachments",
            "list_chats",
            "list_records",
            "models_install",
            "project_brief",
            "projects",
            "query_analytics_builder",
            "query_history",
            "recall_records",
            "record",
            "recurring_failures",
            "resume_context",
            "search",
            "status",
            "trace_change",
            "view"
        ]
    );
    let query = tools
        .iter()
        .find(|tool| tool.name == "query_history")
        .expect("query_history");
    let properties = &query.input_schema["properties"];
    assert!(
        properties.get("request").is_some(),
        "typed requests are discoverable"
    );
    assert!(properties.get("sql").is_none());
    assert!(properties.get("shared").is_none());
    assert!(properties.get("node").is_some());
    let write_guard = write_gate.lock().await;
    let model_permit = model_work.acquire().await.expect("model permit");
    let status = tokio::time::timeout(
        crate::test_support::HANG_GUARD,
        client.call_tool(
            CallToolRequestParams::new("status")
                .with_arguments(json!({"detail":"extended"}).as_object().unwrap().clone()),
        ),
    )
    .await
    .expect("status remains responsive during a mutation and model work")
    .expect("status");
    drop(model_permit);
    drop(write_guard);
    assert_ne!(status.is_error, Some(true));
    let value = serde_json::to_value(&status).expect("serialize");
    assert!(
        value["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("Mash status")
    );
    let body = status.structured_content.as_ref().unwrap().clone();
    assert_eq!(body["ready"], false, "this machine has not indexed yet");
    assert_eq!(body["server"]["state"], "ready");
    assert!(body.get("local_artifacts").is_none());
    assert_eq!(status.structured_content.as_ref(), Some(&body));
    assert_eq!(body["configuration"]["loaded"], true);
    let args = json!({
        "query":"--models-dir=untrusted", "intent":"related-discussion",
        "unit":"messages", "provider":["codex", "claude-code"],
        "chat":["thread-a", "thread-b"], "after":2, "before":3
    })
    .as_object()
    .expect("object")
    .clone();
    let result = client
        .call_tool(CallToolRequestParams::new("search").with_arguments(args))
        .await
        .expect("tools/call");
    assert_eq!(result.is_error, Some(true));
    let value = serde_json::to_value(result).expect("serialize");
    assert!(
        value["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("Mash error")
    );
    let body = &value["structuredContent"];
    assert_eq!(
        body["error"]["kind"], "usage",
        "query cannot inject CLI flags"
    );
    // A configured lexical service can answer before any histories are uploaded.
    // Dummy model assets must never be loaded for this request.
    let models = dir.path().join("models");
    install_test_marker(&models);
    let missing = client
        .call_tool(
            CallToolRequestParams::new("search")
                .with_arguments(json!({"query":"needle"}).as_object().unwrap().clone()),
        )
        .await
        .unwrap();
    assert_ne!(missing.is_error, Some(true), "{missing:?}");
    assert_eq!(
        missing.structured_content.as_ref().unwrap()["results"],
        json!([])
    );
    assert!(!dir.path().join("missing.sqlite3").exists());
    let args = json!({"query":"q", "unexpected":true})
        .as_object()
        .expect("object")
        .clone();
    let invalid = client
        .call_tool(CallToolRequestParams::new("search").with_arguments(args))
        .await
        .expect("invalid argument result");
    assert_eq!(invalid.is_error, Some(true));
    assert!(
        client
            .call_tool(CallToolRequestParams::new("unknown"))
            .await
            .is_err()
    );
    client.cancel().await.expect("client shutdown");
    server.waiting().await.expect("server shutdown");
    assert!(!dir.path().join("missing.sqlite3").exists());
    backend.cleanup().await;
}

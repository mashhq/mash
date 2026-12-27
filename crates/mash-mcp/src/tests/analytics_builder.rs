//! The MCP builder uses the real authenticated service and SQL boundary.
use super::*;

async fn call(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    tool: &'static str,
    arguments: serde_json::Value,
) -> rmcp::model::CallToolResult {
    client
        .call_tool(
            CallToolRequestParams::new(tool).with_arguments(arguments.as_object().unwrap().clone()),
        )
        .await
        .unwrap()
}

async fn assert_sql_is_unavailable_by_default(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
) {
    let absent = client
        .call_tool(CallToolRequestParams::new("query_analytics"))
        .await;
    assert!(absent.is_err());
    let hidden = call(client, "help", json!({"tool":"query_analytics"})).await;
    assert_eq!(hidden.is_error, Some(true));
    let bypass = call(client, "query_history", json!({"sql":"SELECT 1"})).await;
    assert_eq!(bypass.is_error, Some(true), "{bypass:?}");
}

#[tokio::test]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn analytics_builder_mcp_discovers_inspects_executes_and_enforces_scope() {
    let directory = tempfile::tempdir().unwrap();
    let backend = mash_server::test_support::Service::start(directory.path()).await;
    let config = directory.path().join("node.toml");
    std::fs::write(&config, backend.configuration()).unwrap();
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(directory.path().join("models")),
        }),
        gate: Arc::default(),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let running = server.clone();
    let task = tokio::spawn(async move { running.serve(server_io).await.unwrap().waiting().await });
    let client = ().serve(client_io).await.unwrap();

    let catalogue = call(&client, "describe_analytics_builder", json!({})).await;
    assert_ne!(catalogue.is_error, Some(true), "{catalogue:?}");
    let catalogue = catalogue.structured_content.unwrap();
    assert_eq!(catalogue["version"], 1);
    assert_ne!(
        catalogue["examples"].as_array().unwrap(),
        &Vec::<serde_json::Value>::new()
    );

    let request = json!({"version":1,"measures":[{"name":"prompts"}]});
    let inspection = call(&client, "inspect_analytics_query", request.clone()).await;
    assert_ne!(inspection.is_error, Some(true), "{inspection:?}");
    let inspection = inspection.structured_content.unwrap();
    assert_eq!(inspection["grain"], "messages");
    let answer = call(
        &client,
        "query_analytics_builder",
        json!({"request":request}),
    )
    .await;
    assert_ne!(answer.is_error, Some(true), "{answer:?}");
    let answer = answer.structured_content.unwrap();
    assert_eq!(answer["version"], 1);
    assert_eq!(answer["result"]["rows"], json!([[0]]));
    assert!(!answer["result"]["truncated"].as_bool().unwrap());
    assert!(answer["timing_ms"]["total"].as_f64().unwrap() >= 0.0);

    let mut sql = inspection["query"].clone();
    sql["chart"] = serde_json::Value::Null;
    assert_sql_is_unavailable_by_default(&client).await;
    let sql = server
        .query_analytics(Parameters(serde_json::from_value(sql).unwrap()))
        .await;
    assert_ne!(sql.is_error, Some(true), "{sql:?}");
    let sql = sql.structured_content.unwrap();
    assert_eq!(answer["result"]["rows"], sql["rows"]);
    assert_eq!(
        answer["result"]["provenance"]["source_revision"],
        sql["provenance"]["source_revision"]
    );

    for request in [
        json!({"version":1,"measures":[{"name":"prompts"}],"nodes":["unauthorized-machine"]}),
        json!({"version":1,"measures":[{"name":"invented_measure"}]}),
        json!({"version":1,"measures":[{"name":"prompts"}],"sql":"DELETE FROM messages"}),
    ] {
        let rejected = call(
            &client,
            "query_analytics_builder",
            json!({"request":request}),
        )
        .await;
        assert_eq!(rejected.is_error, Some(true), "{rejected:?}");
    }
    // A mistaken query is told what to change, and that retrying will not help.
    let mistaken = server
        .query_analytics(Parameters(
            serde_json::from_value(json!({"sql":"SELECT created_at FROM chats"})).unwrap(),
        ))
        .await;
    assert_eq!(mistaken.is_error, Some(true), "{mistaken:?}");
    let error = &mistaken.structured_content.as_ref().unwrap()["error"];
    assert_eq!(error["kind"], "usage");
    assert_eq!(error["retryable"], false);
    let message = error["message"].as_str().unwrap();
    for part in [
        "column \"created_at\" does not exist (line 1, column 8)",
        "created_at is a column of messages, turns, not of chats",
        "chats has columns:",
    ] {
        assert!(message.contains(part), "{message}");
    }
    let text = mistaken.content[0].as_text().unwrap();
    assert!(
        text.text.contains("does not exist (line 1, column 8)"),
        "{}",
        text.text
    );
    assert!(text.text.contains("Retryable: false"), "{}", text.text);
    client.cancel().await.unwrap();
    task.await.unwrap().unwrap();
    backend.cleanup().await;
}

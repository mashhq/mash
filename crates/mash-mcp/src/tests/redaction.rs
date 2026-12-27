use super::*;

#[tokio::test]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn qdrant_sdk_outputs_mask_credentials_in_view_discovery_and_search() {
    let root = tempfile::tempdir().unwrap();
    let chats = root.path().join("chats");
    std::fs::create_dir(&chats).unwrap();
    std::fs::write(chats.join("session.jsonl"), "{\"type\":\"user\",\"sessionId\":\"session\",\"uuid\":\"message\",\"message\":{\"role\":\"user\",\"content\":\"credentialneedle password=\\\"hunter2\\\"\"}}\n").unwrap();
    let backend = mash_server::test_support::Service::start(root.path()).await;
    let config = root.path().join("node.toml");
    std::fs::write(
        &config,
        format!(
            "{}\n[providers.claude-code]\nroots=['{}']\n",
            backend.configuration().replace("providers={}\n", ""),
            chats.display()
        ),
    )
    .unwrap();
    let configuration = crate::config::load(Some(&config)).unwrap();
    let mash = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(root.path().join("models")),
        }),
        gate: Arc::default(),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { mash.serve(server_io).await.unwrap() });
    let client = ().serve(client_io).await.unwrap();
    let server = serving.await.unwrap();
    let mut message_id = String::new();
    for (tool, arguments) in [
        ("index", json!({"all_history":true})),
        ("view", json!({"id":"message"})),
        ("list_chats", json!({})),
        ("search", json!({"query":"credentialneedle"})),
    ] {
        let arguments = if tool == "view" {
            json!({"id":message_id})
        } else {
            arguments
        };
        let result = client
            .call_tool(
                CallToolRequestParams::new(tool)
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        assert_ne!(result.is_error, Some(true), "{result:?}");
        let output = serde_json::to_string(&result).unwrap();
        assert!(!output.contains("hunter2"));
        if tool == "index" {
            let catalog = crate::shared::catalog(configuration.shared.as_ref().unwrap())
                .await
                .unwrap();
            assert!(
                !catalog.is_empty(),
                "index result {output}, providers {:?}",
                configuration.providers
            );
            message_id = catalog[0].first_message_id.clone().unwrap();
        }
        if tool != "index" {
            assert!(
                output.contains("REDACTED_SECRET") || output.contains("*****"),
                "{output}"
            );
        }
    }
    client.cancel().await.unwrap();
    server.waiting().await.unwrap();
    backend.cleanup().await;
}

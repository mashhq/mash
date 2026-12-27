use super::*;

async fn client(paths: Paths) -> rmcp::service::RunningService<rmcp::RoleClient, ()> {
    let mash = Mash {
        runtime: None,
        paths: Arc::new(paths),
        gate: Arc::default(),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
    };
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move { mash.serve(server_io).await.unwrap().waiting().await });
    ().serve(client_io).await.unwrap()
}

async fn archive(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    name: &'static str,
    directory: &std::path::Path,
) -> CallToolResult {
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        client.call_tool(
            CallToolRequestParams::new(name)
                .with_arguments(json!({"directory":directory}).as_object().unwrap().clone()),
        ),
    )
    .await
    .unwrap()
    .unwrap()
}

#[tokio::test]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn sdk_archive_roundtrip_is_model_free_and_preserves_service_history() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let (first, paths) = super::workflows::decision_history(source.path()).await;
    let second = mash_server::test_support::Service::start(target.path()).await;
    let config = target.path().join("node.toml");
    std::fs::write(&config, second.configuration()).unwrap();
    let source_client = client(paths).await;
    let target_client = client(Paths {
        config: Some(config),
        models_dir: Some(target.path().join("missing-models")),
    })
    .await;
    let directory = source.path().join("archive");
    let exported = archive(&source_client, "export_history", &directory).await;
    assert_ne!(exported.is_error, Some(true), "{exported:?}");
    assert!(
        exported.content[0]
            .as_text()
            .unwrap()
            .text
            .starts_with("Mash history exported")
    );
    let exported = exported.structured_content.unwrap();
    assert_eq!(exported["manifest"]["chats"], 1);
    assert_eq!(exported["manifest"]["messages"], 4);
    assert_eq!(
        archive(&source_client, "export_history", &directory)
            .await
            .is_error,
        Some(true)
    );
    assert_eq!(
        archive(&source_client, "import_history", &directory)
            .await
            .is_error,
        Some(true)
    );
    let imported = archive(&target_client, "import_history", &directory).await;
    assert_ne!(imported.is_error, Some(true), "{imported:?}");
    assert!(
        imported.content[0]
            .as_text()
            .unwrap()
            .text
            .contains("Search ready: true")
    );
    let imported = imported.structured_content.unwrap();
    assert_eq!(imported["receipt"]["chats"], 1);
    assert_eq!(imported["receipt"]["messages"], 4);
    let replayed = archive(&target_client, "import_history", &directory).await;
    assert_ne!(replayed.is_error, Some(true), "{replayed:?}");
    assert_eq!(
        replayed.structured_content.unwrap()["receipt"],
        imported["receipt"]
    );
    for client in [&source_client, &target_client] {
        let response = client
            .call_tool(
                CallToolRequestParams::new("view").with_arguments(
                    json!({"id":"message-2","context":0})
                        .as_object()
                        .unwrap()
                        .clone(),
                ),
            )
            .await
            .unwrap();
        assert_ne!(response.is_error, Some(true), "{response:?}");
        assert_eq!(
            response.structured_content.unwrap()["messages"][0]["content"],
            "Yes, let's use Qdrant."
        );
    }
    assert!(!target.path().join("unused.sqlite3").exists());
    assert!(!target.path().join("missing-models").exists());
    source_client.cancel().await.unwrap();
    target_client.cancel().await.unwrap();
    first.cleanup().await;
    second.cleanup().await;
}

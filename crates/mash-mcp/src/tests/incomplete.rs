use super::*;
use crate::progress::Phase;
use serde::Deserialize;

#[derive(Deserialize)]
struct Summary {
    malformed_records: u64,
    record_diagnostics: crate::ingest::diagnostics::Diagnostics,
}

fn assert_diagnostics(
    diagnostics: &crate::ingest::diagnostics::Diagnostics,
    source: &std::path::Path,
    malformed: u64,
) {
    assert_eq!(u64::try_from(diagnostics.samples.len()).unwrap(), malformed);
    if malformed > 0 {
        let issue = &diagnostics.samples[0];
        assert_eq!(issue.source, source);
        assert_eq!(issue.line, 2);
        assert_eq!(issue.provider, crate::provider::Provider::ClaudeCode);
        assert_eq!(issue.category, crate::ingest::diagnostics::Category::Data);
    }
}

#[tokio::test]
async fn unavailable_service_refuses_index_without_claiming_completion() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    let source = dir.path().join("session.jsonl");
    let native_history = "{\"type\":\"user\",\"sessionId\":\"session\",\"uuid\":\"message\",\"message\":{\"role\":\"user\",\"content\":\"keep this native history\"}}\n";
    std::fs::write(&source, native_history).unwrap();
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers.claude-code]\nroots = [{:?}]\n[server]\ngroup_id = 'group'\nnode_id = 'node'\napi_url = 'http://127.0.0.1:9'\ntoken_env = 'MASH_TEST_API_TOKEN'\n",
            dir.path()
        ),
    )
    .unwrap();
    let models = dir.path().join("models");
    install_test_marker(&models);
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(models),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let (sender, mut events) = tokio::sync::mpsc::channel(64);
    let result = crate::progress::scope(
        sender,
        server.perform(Operation::Index(core::IndexRequest::default())),
    )
    .await;
    assert_eq!(result.is_error, Some(true));
    let text = &result.content[0].as_text().unwrap().text;
    assert!(text.contains("127.0.0.1:9"), "{text}");
    assert!(text.contains("Retryable: true"), "{text}");
    assert_eq!(
        result.structured_content.unwrap()["error"]["retryable"],
        true
    );
    while let Ok(event) = events.try_recv() {
        assert_ne!(event.phase, Phase::Complete);
    }
    assert!(!dir.path().join("index.sqlite3").exists());
    assert_eq!(std::fs::read_to_string(source).unwrap(), native_history);
}

#[tokio::test]
#[ignore = "service-level: requires disposable PostgreSQL and Qdrant (MASH_TEST_*); run via just test-mcp-service"]
async fn qdrant_partial_indexing_streams_retry_status_before_mcp_error_and_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("broken.jsonl");
    std::fs::write(
        &source,
        "\r\n{\"sessionId\":[\"PRIVATE-MCP-RECORD-CANARY\"]}\r\n",
    )
    .unwrap();
    let config = dir.path().join("config.toml");
    let backend = mash_server::test_support::Service::start(dir.path()).await;
    std::fs::write(
        &config,
        format!(
            "{}\n[providers.claude-code]\nroots = [{:?}]\n",
            backend.configuration().replace("providers={}\n", ""),
            dir.path()
        ),
    )
    .unwrap();
    let models = dir.path().join("models");
    install_test_marker(&models);
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(models),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let (read, mut write) = tokio::io::split(client_io);
    let mut read = tokio::io::BufReader::new(read);
    wire_send(&mut write, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"partial-test","version":"1"}}})).await;
    assert_eq!(wire_next(&mut read).await["id"], 1);
    wire_send(
        &mut write,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    let server = serving.await.unwrap();
    for (id, phase, malformed) in [(2, Phase::Incomplete, 1), (3, Phase::Complete, 0)] {
        wire_send(&mut write, json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"index","arguments":{},"_meta":{"progressToken":id}}})).await;
        let mut terminal = None;
        loop {
            let message = wire_next(&mut read).await;
            assert!(!message.to_string().contains("PRIVATE-MCP-RECORD-CANARY"));
            if message.get("id").is_some() {
                assert_eq!(message["id"], id);
                let result: CallToolResult =
                    serde_json::from_value(message["result"].clone()).unwrap();
                assert_eq!(result.is_error.unwrap_or(false), malformed > 0);
                let summary: Summary =
                    serde_json::from_value(result.structured_content.unwrap()).unwrap();
                assert_eq!(summary.malformed_records, malformed);
                assert_diagnostics(&summary.record_diagnostics, &source, malformed);
                break;
            }
            let notification: rmcp::model::ProgressNotificationParam =
                serde_json::from_value(message["params"].clone()).unwrap();
            assert_eq!(
                notification.progress_token,
                rmcp::model::ProgressToken(rmcp::model::NumberOrString::Number(id))
            );
            let event: crate::progress::Event = serde_json::from_value(
                notification.meta.unwrap()["io.getmash/index-progress"].clone(),
            )
            .unwrap();
            if matches!(
                event.phase,
                Phase::Complete | Phase::Incomplete | Phase::SharedPending
            ) {
                assert!(terminal.replace(event.phase).is_none());
                assert_eq!(event.malformed_records, Some(malformed));
                assert_eq!(event.eta_seconds, (malformed == 0).then_some(0));
                assert_diagnostics(
                    event.record_diagnostics.as_ref().unwrap(),
                    &source,
                    malformed,
                );
                if malformed > 0 {
                    let message = notification.message.unwrap();
                    assert!(message.contains("retry required"));
                    assert!(message.contains("1 malformed records"));
                    assert!(message.contains("broken.jsonl"));
                    assert!(!message.contains("ETA"));
                }
            }
        }
        assert_eq!(terminal, Some(phase));
        if malformed > 0 {
            std::fs::remove_file(&source).unwrap();
        }
    }
    drop(write);
    drop(read);
    server.waiting().await.unwrap();
    backend.cleanup().await;
}

#[tokio::test]
async fn mcp_status_reports_unreachable_service() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    std::fs::write(
        &config,
        concat!(
            "version = 1\nproviders = {}\n",
            "[views.build]\nrepresentations = 'lexical-only'\n",
            "[views.query]\nintent = 'exact-mention'\n",
            "[server]\napi_url = 'http://127.0.0.1:9'\ngroup_id='group'\nnode_id='machine'\ntoken_env='MASH_TEST_API_TOKEN'\n",
        ),
    )
    .unwrap();
    let server = Mash {
        runtime: None,
        paths: Arc::new(Paths {
            config: Some(config),
            models_dir: Some(dir.path().join("models")),
        }),
        gate: Arc::new(tokio::sync::Mutex::new(())),
        model_work: Arc::new(tokio::sync::Semaphore::new(1)),
    };
    let result = server
        .perform(Operation::Status {
            coverage: None,
            project: None,
        })
        .await;
    assert_ne!(result.is_error, Some(true));
    let status = result.structured_content.unwrap();
    assert_eq!(status["ready"], false);
    assert_eq!(status["server"]["state"], "unavailable", "{status}");
    assert_eq!(status["server"]["url"], "http://127.0.0.1:9");
    assert!(status["history"].is_null());
    let text = &result.content[0].as_text().unwrap().text;
    assert!(text.contains("Mash server: http://127.0.0.1:9"), "{text}");
    assert!(text.contains("unavailable"), "{text}");
}

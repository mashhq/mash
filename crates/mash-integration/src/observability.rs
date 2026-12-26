use mash_app::observability::test_support::{self, Capture};
use mash_app::observability::*;
use std::sync::{Arc, Mutex};
use tracing::instrument::WithSubscriber;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn qdrant_partial_index_result_is_traced_as_incomplete_without_source_text() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source-canary.jsonl");
    std::fs::write(&source, "malformed-history-canary\n").unwrap();
    let config = directory.path().join("config.toml");
    let service = mash_server::test_support::Service::start(directory.path()).await;
    write_configuration(&config, &service, &source);
    let (bytes, dispatcher) = test_support::capture();
    let result = mash_app::core::execute(mash_app::core::Request {
        paths: mash_app::core::Paths {
            config: Some(config.clone()),
            models_dir: None,
        },
        operation: mash_app::core::Operation::Index(mash_app::core::IndexRequest::default()),
    })
    .with_subscriber(dispatcher)
    .await
    .unwrap();
    assert!(result.needs_retry());
    let output = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    let completed = output
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["fields"]["message"] == "request completed")
        .collect::<Vec<_>>();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0]["fields"]["outcome"], "incomplete");
    assert!(!output.contains("source-canary"));
    assert!(!output.contains("malformed-history-canary"));
    assert_eq!(
        service
            .store
            .history()
            .counts(&service.identity)
            .await
            .unwrap()
            .messages,
        0
    );
    service.cleanup().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_requests_keep_blocking_spans_and_exclude_dependency_payloads() {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let capture = Capture(bytes.clone());
    let dispatcher = tracing::Dispatch::new(subscriber(move || capture.clone()));
    let request = |id| {
        let dispatcher = dispatcher.clone();
        async move {
            use tracing::Instrument;
            async {
                mash_app::blocking(move || {
                    let _stage = tracing::info_span!("blocking_stage").entered();
                    tracing::info!(outcome = "success", "blocking completed");
                    tracing::info!(target: "reqwest", secret = "credential-canary", "excluded dependency");
                    Ok(())
                }).await.unwrap();
            }.instrument(tracing::info_span!("request", request_id = id))
                .await;
        }
        .with_subscriber(dispatcher)
    };
    tokio::join!(request(11_u64), request(22_u64));
    let output = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    assert!(!output.contains("credential-canary"));
    let mut requests = std::collections::BTreeSet::new();
    for line in output.lines() {
        let event: serde_json::Value = serde_json::from_str(line).unwrap();
        if event["fields"]["message"] == "blocking completed" {
            let spans = event["spans"].as_array().unwrap();
            requests.insert(spans[0]["request_id"].as_u64().unwrap());
            assert_eq!(spans[1]["name"], "blocking_stage");
        }
    }
    assert_eq!(requests, [11, 22].into());
    assert!(output.contains("time.busy"));
}

#[tokio::test]
async fn failed_core_request_does_not_record_query_filters_paths_or_error_text() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "version = 1\nproviders = {}\n").unwrap();
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let capture = Capture(bytes.clone());
    let subscriber = subscriber(move || capture.clone());
    let request = mash_app::core::Request {
        paths: mash_app::core::Paths {
            config: Some(config.clone()),
            models_dir: None,
        },
        operation: mash_app::core::Operation::Search {
            fusion: mash_app::views::config::FusionOverrides::default(),
            ranking: None,
            vector_search: None,
            diagnostics: false,
            query: "query-canary".into(),
            intent: None,
            limit: Some(5),
            offset: 0,
            unit: Some(mash_app::search_results::SearchUnit::Chats),
            filters: Box::default(),
        },
    };
    assert!(
        mash_app::core::execute(request)
            .with_subscriber(subscriber)
            .await
            .is_err()
    );
    let output = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    assert!(!output.contains("query-canary"));
    assert!(!output.contains("path-canary"));
    assert!(!output.contains("mutually exclusive"));
    assert!(output.contains("Configuration"), "{output}");
    assert!(output.contains("request_id"));
}

fn write_configuration(
    config: &std::path::Path,
    service: &mash_server::test_support::Service,
    source: &std::path::Path,
) {
    std::fs::write(
        config,
        service.configuration().replace(
            "providers={}",
            &format!("providers={{claude-code={{roots=[{source:?}]}}}}\n[index]\nall_history=true"),
        ),
    )
    .unwrap();
}

#[tokio::test]
async fn parser_threads_inherit_request_context_without_recording_source_content() {
    use tracing::Instrument;
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("path-canary.jsonl");
    std::fs::write(&source, r#"{"type":"user","sessionId":"parent","uuid":"u1","message":{"role":"user","content":"history-canary"}}"#).unwrap();
    let (bytes, dispatcher) = test_support::capture();
    async {
        mash_app::blocking(move || {
            let history = mash_ingest::HistorySource::file(&source);
            let mut stamp = history.stamp()?;
            let parsed = mash_ingest::parse_source_with_retries(
                &history,
                &mut stamp,
                mash_ingest::Parser::Custom(|source| {
                    mash_ingest::parsers::parse_claude(&source.identity.path)
                }),
            )?;
            assert_eq!(parsed.chat.unwrap().messages.len(), 1);
            Ok(())
        })
        .instrument(tracing::info_span!("request", request_id = 44_u64))
        .await
        .unwrap();
    }
    .with_subscriber(dispatcher)
    .await;
    let output = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    assert!(!output.contains("path-canary"));
    assert!(!output.contains("history-canary"));
    let mut parsed = false;
    for line in output.lines() {
        let event: serde_json::Value = serde_json::from_str(line).unwrap();
        if event["span"]["name"] == "parse_source" {
            assert_eq!(event["spans"][0]["request_id"], 44);
            parsed = true;
        }
    }
    assert!(parsed);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL, Qdrant, and installed MASH_TEST_MODELS_DIR"]
async fn real_model_index_traces_connector_io_and_service_inference_without_history() {
    use tracing::Instrument;
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("path-canary.jsonl");
    std::fs::write(&source, r#"{"type":"user","sessionId":"parent","uuid":"u1","message":{"role":"user","content":"history-canary about indexing search models"}}"#).unwrap();
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let service =
        mash_server::test_support::Service::start_with_models(directory.path(), &models).await;
    let config = directory.path().join("config.toml");
    write_configuration(&config, &service, &source);
    let (bytes, dispatcher) = test_support::capture();
    let response = mash_app::core::execute(mash_app::core::Request {
        paths: mash_app::core::Paths {
            config: Some(config),
            models_dir: None,
        },
        operation: mash_app::core::Operation::Index(mash_app::core::IndexRequest::default()),
    })
    .with_subscriber(dispatcher)
    .await
    .unwrap();
    assert!(matches!(response, mash_app::core::Response::Index(_)));
    assert_eq!(
        service
            .store
            .history()
            .counts(&service.identity)
            .await
            .unwrap()
            .messages,
        1
    );
    // HTTP owns a distinct service request. Trace inference at its actual service boundary.
    let (service_bytes, service_dispatcher) = test_support::capture();
    let replayed = async {
        service
            .store
            .replay(&service.identity, &models)
            .instrument(tracing::info_span!("service_replay", request_id = 55_u64))
            .await
            .unwrap()
    }
    .with_subscriber(service_dispatcher)
    .await;
    assert_eq!(replayed.embeddings, 1);
    let mut captured = bytes.lock().unwrap().clone();
    captured.extend_from_slice(&service_bytes.lock().unwrap());
    let output = String::from_utf8(captured).unwrap();
    assert!(!output.contains("path-canary"));
    assert!(!output.contains("history-canary"));
    let mut stages = std::collections::BTreeSet::new();
    for line in output.lines() {
        let event: serde_json::Value = serde_json::from_str(line).unwrap();
        if let Some(name) = event["span"]["name"].as_str() {
            stages.insert(name.to_owned());
            if matches!(
                name,
                "cpu_embedding_batch" | "coreml_embedding_batch" | "qdrant_staging_flush"
            ) {
                assert_eq!(event["spans"][0]["name"], "service_replay");
                assert_eq!(event["spans"][0]["request_id"], 55);
            }
        }
    }
    for stage in [
        "connector_scan",
        "connector_read",
        "embedding_wave",
        "qdrant_staging_flush",
    ] {
        assert!(
            stages.contains(stage),
            "missing stage {stage} in {stages:?}"
        );
    }
    let inference = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "coreml_embedding_batch"
    } else {
        "cpu_embedding_batch"
    };
    assert!(stages.contains(inference));
    service.cleanup().await;
}

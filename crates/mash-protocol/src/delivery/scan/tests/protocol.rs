use super::*;
use axum::{body::Bytes, http::HeaderMap, response::IntoResponse};
use mash_model::service_protocol::{OLDEST_HEADER, PROTOCOL_HEADER};
use std::sync::{
    Arc,
    atomic::{AtomicU32, AtomicUsize, Ordering},
};

async fn upgradable_service() -> (
    SharedConfig,
    Arc<AtomicU32>,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let version = Arc::new(AtomicU32::new(PROTOCOL - 1));
    let applied = Arc::new(AtomicUsize::new(0));
    let service_version = version.clone();
    let service_applied = applied.clone();
    let receive = post(
        move |uri: axum::http::Uri, headers: HeaderMap, body: Bytes| {
            let version = service_version.clone();
            let applied = service_applied.clone();
            async move {
                let protocol = version.load(Ordering::SeqCst);
                let client = headers[PROTOCOL_HEADER]
                    .to_str()
                    .unwrap()
                    .parse::<u32>()
                    .unwrap();
                let mut response = if client > protocol {
                    (
                        axum::http::StatusCode::BAD_REQUEST,
                        "upgrade service before reading this command",
                    )
                        .into_response()
                } else {
                    let accept = |upload: mash_ingest::ingestion::Upload| {
                        upload.validate().unwrap();
                        applied.fetch_add(1, Ordering::SeqCst);
                        mash_ingest::ingestion::Receipt {
                            instance: upload.instance,
                            sequence: upload.sequence,
                            digest: upload.digest,
                            history_revision: upload.sequence,
                            outcome: mash_ingest::ingestion::Outcome::Applied,
                        }
                    };
                    if uri.path().ends_with("/batch") {
                        let batch: mash_ingest::ingestion::UploadBatch =
                            serde_json::from_slice(&body).unwrap();
                        axum::Json(batch.uploads.into_iter().map(accept).collect::<Vec<_>>())
                            .into_response()
                    } else {
                        axum::Json(accept(serde_json::from_slice(&body).unwrap())).into_response()
                    }
                };
                response
                    .headers_mut()
                    .insert(PROTOCOL_HEADER, protocol.into());
                response
                    .headers_mut()
                    .insert(OLDEST_HEADER, (protocol - 1).into());
                response
            }
        },
    );
    let app = Router::new()
        .route("/v1/ingestion", receive.clone())
        .route("/v1/ingestion/batch", receive);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = SharedConfig {
        group_id: "group".into(),
        node_id: "machine".into(),
        api_url: format!("http://{address}"),
        token_env: "MASH_TEST_API_TOKEN".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    (config, version, applied, server)
}

/// An old service refuses before decoding a new client's commands. The
/// exact pending command survives reopening and resumes after its upgrade.
#[tokio::test]
async fn delivery_service_upgrade_preserves_pending_uploads() {
    let (config, version, applied, server) = upgradable_service().await;
    let root = tempfile::tempdir().unwrap();
    let history = root.path().join("history");
    std::fs::create_dir(&history).unwrap();
    claude_session(&history, "session", "hello");
    let options = IndexOptions {
        providers: [(crate::provider::Provider::ClaudeCode, vec![history])]
            .into_iter()
            .collect(),
        roots_are_authoritative: true,
        since_days: None,
        reach: mash_ingest::discovery::Reach::Everything,
    };
    let policy = Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 2,
    };
    let directory = root.path().join("queue");
    let pending = || {
        let queue = Queue::open(&directory, &crate::delivery::target(&config)).unwrap();
        let upload = queue.front().unwrap().unwrap();
        assert!(matches!(upload.command, Command::StartScan { .. }));
        assert_eq!(
            crate::delivery::inspect(&directory)
                .unwrap()
                .unwrap()
                .history_revision,
            0
        );
        serde_json::to_value(upload).unwrap()
    };
    let mut previous = None;
    for _ in 0..2 {
        let error = run(&config, &directory, options.clone(), policy.clone())
            .await
            .unwrap_err();
        assert_eq!(error.error.kind, mash_model::ErrorKind::SchemaIncompatible);
        assert!(
            error.error.message.contains("Upgrade the service"),
            "{error:?}"
        );
        assert_eq!(applied.load(Ordering::SeqCst), 0);
        let upload = pending();
        if let Some(previous) = &previous {
            assert_eq!(previous, &upload);
        }
        previous = Some(upload);
    }
    version.store(PROTOCOL, Ordering::SeqCst);
    let summary = run(&config, &directory, options, policy).await.unwrap();
    assert_eq!(summary.uploaded_sources, 1);
    assert_eq!(
        crate::delivery::inspect(&directory)
            .unwrap()
            .unwrap()
            .pending_commands,
        0
    );
    assert!(applied.load(Ordering::SeqCst) > 0);
    server.abort();
}

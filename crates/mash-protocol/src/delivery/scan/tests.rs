use super::*;
use axum::{Router, routing::post};

mod capture;

#[tokio::test]
async fn missing_reader_package_fails_before_opening_the_ingestion_queue() {
    let directory = tempfile::tempdir().unwrap();
    let queue = directory.path().join("queue");
    let config = SharedConfig {
        group_id: "group".into(),
        node_id: "machine".into(),
        api_url: "http://127.0.0.1:1".into(),
        token_env: "MASH_TEST_API_TOKEN".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    let options = IndexOptions {
        providers: [(Provider::Codex, vec![directory.path().to_owned()])].into(),
        roots_are_authoritative: true,
        since_days: None,
        reach: discovery::Reach::Everything,
    };
    let policy = Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 1,
    };
    let error = super::run_scan(
        &config,
        &queue,
        options,
        policy,
        Packages::default(),
        &Catalog::default(),
    )
    .await
    .unwrap_err();
    assert!(
        error
            .error
            .message
            .contains("history connector codex is missing")
    );
    assert!(!queue.exists());
}

/// A service that applies every upload, records each command's kind, the
/// reach of a scan that reads less than everything and the number of sources
/// an observation batch names, and says it speaks
/// `protocol` (or nothing, for `None`). With `reject_deltas` it rejects
/// every commit of a source begun as a delta, as one whose base it no longer
/// holds.
pub(super) async fn recording_service(
    protocol: Option<u32>,
    reject_deltas: bool,
) -> (SharedConfig, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use mash_model::service_protocol::{OLDEST_HEADER, PROTOCOL_HEADER, VERSION_HEADER};
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    let delta = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let apply = move |upload: mash_ingest::ingestion::Upload| {
        upload.validate().unwrap();
        let mut outcome = mash_ingest::ingestion::Outcome::Applied;
        let entry = match &upload.command {
            Command::StartScan { selection, .. } if !selection.is_everything() => {
                format!("start-scan:{}", selection.as_str())
            }
            Command::ObserveSources { sources, .. } => {
                format!("observe-sources:{}", sources.len())
            }
            Command::BeginSource { base, .. } => {
                delta.store(base.is_some(), std::sync::atomic::Ordering::Relaxed);
                if base.is_some() {
                    "begin-delta"
                } else {
                    "begin-source"
                }
                .to_owned()
            }
            Command::CommitSource { .. }
                if reject_deltas && delta.load(std::sync::atomic::Ordering::Relaxed) =>
            {
                outcome = mash_ingest::ingestion::Outcome::Rejected {
                    message: "base no longer held".into(),
                };
                "commit-rejected".to_owned()
            }
            command => serde_json::to_value(command).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_owned(),
        };
        log.lock().unwrap().push(entry);
        mash_ingest::ingestion::Receipt {
            instance: upload.instance,
            sequence: upload.sequence,
            digest: upload.digest,
            history_revision: upload.sequence,
            outcome,
        }
    };
    let apply_batch = apply.clone();
    let app = Router::new()
        .route(
            "/v1/ingestion",
            post(move |axum::Json(upload)| std::future::ready(axum::Json(apply(upload)))),
        )
        .route(
            "/v1/ingestion/batch",
            post(
                move |axum::Json(batch): axum::Json<mash_ingest::ingestion::UploadBatch>| {
                    batch.validate().unwrap();
                    let receipts = batch
                        .uploads
                        .into_iter()
                        .map(&apply_batch)
                        .collect::<Vec<_>>();
                    std::future::ready(axum::Json(receipts))
                },
            ),
        )
        .layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| async move {
                let mut response = next.run(request).await;
                if let Some(protocol) = protocol {
                    let headers = response.headers_mut();
                    headers.insert(PROTOCOL_HEADER, protocol.into());
                    headers.insert(OLDEST_HEADER, (protocol - 1).into());
                    headers.insert(VERSION_HEADER, "9.0.0".parse().unwrap());
                }
                response
            },
        ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = SharedConfig {
        group_id: "group".into(),
        node_id: "machine".into(),
        api_url: format!("http://{address}"),
        token_env: "MASH_TEST_API_TOKEN".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    (config, seen)
}

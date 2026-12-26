use super::*;
use axum::{Router, routing::post};
use mash_model::service_protocol::PROTOCOL;

mod capture;
mod protocol;
mod reading;

async fn run(
    config: &SharedConfig,
    directory: &Path,
    options: IndexOptions,
    policy: Policy,
) -> Result<Summary, AppError> {
    // Keep exercising legacy capture helpers with the fixtures they were
    // written for. The application entry point always requires a package.
    super::run_scan(
        config,
        directory,
        options,
        policy,
        Packages::default(),
        &Catalog::default(),
        true,
    )
    .await
}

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
        false,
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

#[tokio::test]
async fn delivery_scan_reuses_acknowledged_sources_and_replays_changed_policy() {
    let app = Router::new().route(
        "/v1/ingestion",
        post(
            |axum::Json(upload): axum::Json<mash_ingest::ingestion::Upload>| async move {
                upload.validate().unwrap();
                axum::Json(mash_ingest::ingestion::Receipt {
                    instance: upload.instance,
                    sequence: upload.sequence,
                    digest: upload.digest,
                    history_revision: upload.sequence,
                    outcome: mash_ingest::ingestion::Outcome::Applied,
                })
            },
        ),
    );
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
    let root = tempfile::tempdir().unwrap();
    let history = root.path().join("history");
    std::fs::create_dir(&history).unwrap();
    std::fs::write(history.join("session.jsonl"), "{\"type\":\"user\",\"sessionId\":\"session\",\"uuid\":\"message\",\"message\":{\"role\":\"user\",\"content\":\"hello\"}}\n").unwrap();
    let options = IndexOptions {
        providers: [(crate::provider::Provider::ClaudeCode, vec![history])]
            .into_iter()
            .collect(),
        roots_are_authoritative: true,
        since_days: None,
        reach: mash_ingest::discovery::Reach::Everything,
    };
    let mut policy = Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 2,
    };
    let queue = root.path().join("queue");
    let first = run(&config, &queue, options.clone(), policy.clone())
        .await
        .unwrap();
    assert_eq!(first.scanned_sources, 1);
    assert_eq!(first.uploaded_sources, 1);
    let second = run(&config, &queue, options.clone(), policy.clone())
        .await
        .unwrap();
    assert_eq!(second.unchanged_sources, 1);
    assert_eq!(second.uploaded_sources, 0);
    policy.redaction = crate::redaction::Policy::new(false);
    let third = run(&config, &queue, options, policy).await.unwrap();
    assert_eq!(third.uploaded_sources, 1);
    assert_eq!(third.unchanged_sources, 0);
    assert!(third.history_revision > second.history_revision);
    server.abort();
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

fn claude_session(directory: &Path, name: &str, text: &str) {
    std::fs::write(
        directory.join(format!("{name}.jsonl")),
        format!("{{\"type\":\"user\",\"sessionId\":\"{name}\",\"uuid\":\"{name}-message\",\"message\":{{\"role\":\"user\",\"content\":\"{text}\"}}}}\n"),
    )
    .unwrap();
}

/// An index that finds nothing new sends its unchanged sources in one batch
/// to a service that takes batches, and one by one to a service that has not
/// said it does; a source that grows is read and sent again either way.
#[tokio::test]
async fn delivery_unchanged_sources_are_observed_in_one_batch_and_growth_is_sent() {
    for (protocol, unchanged) in [
        (Some(PROTOCOL), vec!["observe-sources:3".to_owned()]),
        (None, vec!["observe-source".to_owned(); 3]),
    ] {
        let (config, seen) = recording_service(protocol, false).await;
        let root = tempfile::tempdir().unwrap();
        let history = root.path().join("history");
        std::fs::create_dir(&history).unwrap();
        for name in ["one", "two", "three"] {
            claude_session(&history, name, "hello");
        }
        let options = IndexOptions {
            providers: [(crate::provider::Provider::ClaudeCode, vec![history.clone()])]
                .into_iter()
                .collect(),
            roots_are_authoritative: true,
            since_days: Some(90),
            reach: mash_ingest::discovery::Reach::Everything,
        };
        let policy = Policy {
            attachments: crate::attachments::Configuration::default(),
            redaction: crate::redaction::Policy::ON,
            reread: false,
            parallel_reads: 2,
        };
        let queue = root.path().join("queue");
        let first = run(&config, &queue, options.clone(), policy.clone())
            .await
            .unwrap();
        assert_eq!(first.uploaded_sources, 3);
        seen.lock().unwrap().clear();

        let idle = run(&config, &queue, options.clone(), policy.clone())
            .await
            .unwrap();
        assert_eq!((idle.unchanged_sources, idle.uploaded_sources), (3, 0));
        let mut expected = vec!["start-scan".to_owned()];
        expected.extend(unchanged.clone());
        expected.push("finish-scan".to_owned());
        assert_eq!(*seen.lock().unwrap(), expected, "protocol {protocol:?}");
        seen.lock().unwrap().clear();

        // The transcript an agent is writing to grows between passes.
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(history.join("two.jsonl"))
            .unwrap();
        std::io::Write::write_all(&mut file, b"{\"type\":\"user\",\"sessionId\":\"two\",\"uuid\":\"two-later\",\"parentUuid\":\"two-message\",\"message\":{\"role\":\"user\",\"content\":\"more\"}}\n").unwrap();
        drop(file);
        let grown = run(&config, &queue, options, policy).await.unwrap();
        assert_eq!((grown.unchanged_sources, grown.uploaded_sources), (2, 1));
        let sent = seen.lock().unwrap().clone();
        assert!(sent.contains(&"commit-source".to_owned()), "{sent:?}");
        let observed: Vec<_> = sent
            .iter()
            .filter(|kind| kind.starts_with("observe-source"))
            .collect();
        match protocol {
            Some(_) => assert_eq!(observed, ["observe-sources:2"]),
            None => assert_eq!(observed.len(), 2),
        }
    }
}

/// A grown Claude Code session is sent as a delta to a compatible service;
/// a delta the service rejects is sent whole in the same pass, and a service
/// that has not said it takes deltas gets the whole source.
#[tokio::test]
async fn delivery_a_grown_session_is_sent_as_a_delta_and_whole_when_rejected() {
    for (protocol, reject, expected) in [
        (Some(PROTOCOL), false, vec!["begin-delta", "commit-source"]),
        (
            Some(PROTOCOL),
            true,
            vec![
                "begin-delta",
                "commit-rejected",
                "begin-source",
                "commit-source",
            ],
        ),
        (None, false, vec!["begin-source", "commit-source"]),
    ] {
        let (config, seen) = recording_service(protocol, reject).await;
        let root = tempfile::tempdir().unwrap();
        let history = root.path().join("history");
        std::fs::create_dir(&history).unwrap();
        claude_session(&history, "long", "hello");
        let options = IndexOptions {
            providers: [(crate::provider::Provider::ClaudeCode, vec![history.clone()])]
                .into_iter()
                .collect(),
            roots_are_authoritative: true,
            since_days: Some(90),
            reach: mash_ingest::discovery::Reach::Everything,
        };
        let policy = Policy {
            attachments: crate::attachments::Configuration::default(),
            redaction: crate::redaction::Policy::ON,
            reread: false,
            parallel_reads: 2,
        };
        let queue = root.path().join("queue");
        run(&config, &queue, options.clone(), policy.clone())
            .await
            .unwrap();
        // The read left where its parse stopped, for the next to resume.
        let kept = std::fs::read_dir(&queue)
            .unwrap()
            .filter(|entry| {
                entry
                    .as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("parse-")
            })
            .count();
        assert_eq!(kept, 2);
        seen.lock().unwrap().clear();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(history.join("long.jsonl"))
            .unwrap();
        std::io::Write::write_all(&mut file, b"{\"type\":\"user\",\"sessionId\":\"long\",\"uuid\":\"long-later\",\"parentUuid\":\"long-message\",\"message\":{\"role\":\"user\",\"content\":\"more\"}}\n").unwrap();
        drop(file);
        let grown = run(&config, &queue, options, policy).await.unwrap();
        assert_eq!((grown.uploaded_sources, grown.rejected_sources), (1, 0));
        let sent: Vec<_> = seen
            .lock()
            .unwrap()
            .iter()
            .filter(|kind| kind.starts_with("begin") || kind.starts_with("commit"))
            .cloned()
            .collect();
        assert_eq!(sent, expected, "{protocol:?} {reject}");
    }
}

/// Of a store that keeps several sessions, a pass of named sessions reads
/// and uploads only those, says so when it starts its scan, and leaves the
/// others as they were.
#[tokio::test]
async fn delivery_a_pass_of_sessions_reads_only_those_of_a_shared_store() {
    let (config, seen) = recording_service(Some(PROTOCOL), false).await;
    let root = tempfile::tempdir().unwrap();
    let store = root.path().join("opencode.db");
    drop(mash_ingest::test_support::opencode::fixture(&store));
    let policy = Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        // The pass of named sessions reads them through the parallel path.
        parallel_reads: 3,
    };
    let queue = root.path().join("queue");
    let sessions = IndexOptions {
        providers: [(crate::provider::Provider::Opencode, vec![store.clone()])].into(),
        roots_are_authoritative: false,
        since_days: None,
        reach: mash_ingest::discovery::Reach::Sessions(["alpha".to_owned()].into()),
    };
    let summary = run(&config, &queue, sessions, policy.clone())
        .await
        .unwrap();
    assert_eq!(summary.scanned_sources, 1);
    assert_eq!(summary.uploaded_sources, 1);
    assert_eq!(summary.incomplete_scans, 0);
    let commands = std::mem::take(&mut *seen.lock().unwrap());
    assert_eq!(commands[0], "start-scan:sessions", "{commands:?}");
    assert_eq!(
        commands
            .iter()
            .filter(|command| command.starts_with("begin"))
            .count(),
        1,
        "{commands:?}"
    );
    // A whole pass afterwards reads the other session for the first time
    // and finds the cited one unchanged.
    let whole = mash_ingest::test_support::opencode::options(&store);
    let summary = run(&config, &queue, whole, policy).await.unwrap();
    assert_eq!(summary.scanned_sources, 2);
    assert_eq!(summary.uploaded_sources, 1);
    assert_eq!(summary.unchanged_sources, 1);
}

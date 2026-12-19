//! Several sources parsed at once are queued most recently changed first,
//! and a later pass finds them all unchanged.
use super::*;
use std::sync::{Arc, Mutex};

/// A service that applies every upload and records each source begun, by
/// the modification time its stamp carries, and each command's kind.
async fn ordering_service() -> (SharedConfig, Arc<Mutex<Vec<i64>>>, Arc<Mutex<Vec<String>>>) {
    use mash_model::service_protocol::{OLDEST_HEADER, PROTOCOL_HEADER, VERSION_HEADER};
    let begun = Arc::new(Mutex::new(Vec::new()));
    let kinds = Arc::new(Mutex::new(Vec::new()));
    let (begun_log, kinds_log) = (begun.clone(), kinds.clone());
    let apply = move |upload: mash_ingest::ingestion::Upload| {
        upload.validate().unwrap();
        if let Command::BeginSource { stamp, .. } = &upload.command {
            begun_log.lock().unwrap().push(stamp.modified_ns);
        }
        kinds_log.lock().unwrap().push(
            serde_json::to_value(&upload.command).unwrap()["kind"]
                .as_str()
                .unwrap()
                .to_owned(),
        );
        mash_ingest::ingestion::Receipt {
            instance: upload.instance,
            sequence: upload.sequence,
            digest: upload.digest,
            history_revision: upload.sequence,
            outcome: mash_ingest::ingestion::Outcome::Applied,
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
                let headers = response.headers_mut();
                headers.insert(PROTOCOL_HEADER, PROTOCOL.into());
                headers.insert(OLDEST_HEADER, (PROTOCOL - 1).into());
                headers.insert(VERSION_HEADER, "9.0.0".parse().unwrap());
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
    (config, begun, kinds)
}

#[tokio::test]
async fn delivery_parallel_reads_queue_sources_most_recently_changed_first() {
    for parallel_reads in [1, 3, 16] {
        let (config, begun, kinds) = ordering_service().await;
        let root = tempfile::tempdir().unwrap();
        let history = root.path().join("history");
        std::fs::create_dir(&history).unwrap();
        let now = std::time::SystemTime::now();
        // Discovery finds them by name; their ages say another order.
        for (name, minutes) in [
            ("a", 30),
            ("b", 5),
            ("c", 50),
            ("d", 1),
            ("e", 20),
            ("f", 40),
        ] {
            claude_session(&history, name, "hello");
            std::fs::File::options()
                .write(true)
                .open(history.join(format!("{name}.jsonl")))
                .unwrap()
                .set_modified(now - std::time::Duration::from_secs(60 * minutes))
                .unwrap();
        }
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
            parallel_reads,
        };
        let queue = root.path().join("queue");
        let first = run(&config, &queue, options.clone(), policy.clone())
            .await
            .unwrap();
        assert_eq!(first.uploaded_sources, 6);
        let order = begun.lock().unwrap().clone();
        let mut newest_first = order.clone();
        newest_first.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(order, newest_first, "{parallel_reads} at once");
        // Each source's commands stay together, in the order it began.
        let sent = kinds.lock().unwrap().clone();
        let mut open = false;
        for kind in &sent {
            match kind.as_str() {
                "begin-source" => {
                    assert!(!open, "{sent:?}");
                    open = true;
                }
                "commit-source" => {
                    assert!(open, "{sent:?}");
                    open = false;
                }
                _ => {}
            }
        }
        let again = run(&config, &queue, options, policy).await.unwrap();
        assert_eq!((again.unchanged_sources, again.uploaded_sources), (6, 0));
    }
}

/// A change to one agent's reading leaves its sources' checkpoints at an
/// earlier version: only they are read again, and the queue's status counts
/// only them.
#[tokio::test]
async fn delivery_one_agents_earlier_reading_rereads_only_its_sources() {
    let (config, _, _) = ordering_service().await;
    let root = tempfile::tempdir().unwrap();
    let (claude, codex) = (root.path().join("claude"), root.path().join("codex"));
    std::fs::create_dir(&claude).unwrap();
    std::fs::create_dir(&codex).unwrap();
    for name in ["one", "two"] {
        claude_session(&claude, name, "hello");
    }
    super::capture::write_codex(&codex.join("rollout.jsonl"));
    let options = IndexOptions {
        providers: [
            (crate::provider::Provider::ClaudeCode, vec![claude]),
            (crate::provider::Provider::Codex, vec![codex]),
        ]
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
        parallel_reads: 3,
    };
    let queue = root.path().join("queue");
    let first = run(&config, &queue, options.clone(), policy.clone())
        .await
        .unwrap();
    assert_eq!(first.uploaded_sources, 3);
    assert_eq!(
        crate::delivery::inspect(&queue)
            .unwrap()
            .unwrap()
            .reread_sources,
        0
    );
    let earlier =
        mash_ingest::certificate::interpretation_version(crate::provider::Provider::ClaudeCode) - 1;
    rusqlite::Connection::open(queue.join("queue.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE checkpoints SET stamp = json_set(stamp, '$.interpretation_version', ?1)
             WHERE source LIKE 'claude-code:%'",
            [earlier],
        )
        .unwrap();
    assert_eq!(
        crate::delivery::inspect(&queue)
            .unwrap()
            .unwrap()
            .reread_sources,
        2
    );
    let again = run(&config, &queue, options, policy).await.unwrap();
    assert_eq!((again.uploaded_sources, again.unchanged_sources), (2, 1));
    assert_eq!(
        crate::delivery::inspect(&queue)
            .unwrap()
            .unwrap()
            .reread_sources,
        0
    );
}

/// Sources parsed at once keep the pass's tracing context: each parse's
/// span reaches the subscriber the pass runs under.
#[tokio::test]
async fn delivery_parallel_parses_are_traced_under_the_pass() {
    use tracing::instrument::WithSubscriber as _;
    let (config, _, _) = ordering_service().await;
    let root = tempfile::tempdir().unwrap();
    let history = root.path().join("history");
    std::fs::create_dir(&history).unwrap();
    for name in ["one", "two", "three"] {
        claude_session(&history, name, "hello");
    }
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
        parallel_reads: 3,
    };
    let (bytes, dispatcher) = mash_search::observability::test_support::capture();
    let queue = root.path().join("queue");
    run(&config, &queue, options, policy)
        .with_subscriber(dispatcher)
        .await
        .unwrap();
    let output = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    let parses = output
        .lines()
        .filter(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["span"]["name"]
                == "parse_source"
        })
        .count();
    assert!(parses >= 3, "{output}");
}

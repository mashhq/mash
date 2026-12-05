use super::*;
use axum::{Router, routing::post};

mod capture;

#[tokio::test]
async fn delivery_scan_reuses_acknowledged_sources_and_replays_changed_policy() {
    let app = Router::new().route(
        "/v1/ingestion",
        post(
            |axum::Json(upload): axum::Json<mash_silver::ingestion::Upload>| async move {
                upload.validate().unwrap();
                axum::Json(mash_silver::ingestion::Receipt {
                    instance: upload.instance,
                    sequence: upload.sequence,
                    digest: upload.digest,
                    history_revision: upload.sequence,
                    outcome: mash_silver::ingestion::Outcome::Applied,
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
    };
    let mut policy = Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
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

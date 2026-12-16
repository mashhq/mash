use super::client::{Endpoint, get, post, response};
use super::retrieval::{CONTEXT_DEADLINE, context_documents};
use super::*;
use crate::config::SharedConfig;
use crate::search_results::SearchUnit;
use crate::storage::{Message, SearchHit};
use crate::views::readiness::{Artifacts, State};
use std::time::Duration;

mod context_batch;
mod correlation;
mod decoding;

#[test]
fn node_freshness_preserves_unknown_artifact_states_from_older_responses() {
    let response = r#"{
        "node_id":"node", "instance":"node-instance", "revision":1, "last_synced_at":null,
        "last_updated_at":null, "chats":0, "messages":0
    }"#;
    let node: NodeFreshness = serde_json::from_str(response).unwrap();
    assert!(node.artifacts.is_none());
    assert!(node.source_coverage.is_none());
    let encoded = serde_json::to_string(&node).unwrap();
    assert!(!encoded.contains("\"artifacts\""));
    assert!(!encoded.contains("\"source_coverage\""));
    let reported = r#"{
        "node_id":"node", "instance":"node-instance", "revision":1, "last_synced_at":null,
        "last_updated_at":null, "chats":0, "messages":0,
        "artifacts":{"metadata":"ready","lexical":"stale","dense":"disabled"}
    }"#;
    let node: NodeFreshness = serde_json::from_str(reported).unwrap();
    assert_eq!(
        node.artifacts,
        Some(Artifacts {
            metadata: State::Ready,
            lexical: State::Stale,
            dense: State::Disabled,
        })
    );
    let encoded = serde_json::to_string(&node).unwrap();
    let decoded: NodeFreshness = serde_json::from_str(&encoded).unwrap();
    assert_eq!(decoded.artifacts, node.artifacts);
    assert!(
        serde_json::from_str::<NodeFreshness>(&reported.replace("disabled", "invented")).is_err()
    );
}

#[test]
fn freshness_source_certificate_is_typed_and_distinct_from_shared_identity() {
    let response = r#"{
        "node_id":"node", "instance":"node-instance", "revision":100, "last_synced_at":null,
        "last_updated_at":null, "chats":0, "messages":0,
        "source_coverage":{"revision":7,"interpretation_version":1,
            "completeness":"incomplete","rejected_sources":2}
    }"#;
    let node: NodeFreshness = serde_json::from_str(response).unwrap();
    assert_eq!(
        node.source_coverage,
        Some(crate::ingest::certificate::Certificate {
            revision: 7,
            interpretation_version: 1,
            completeness: crate::ingest::certificate::Completeness::Incomplete,
            rejected_sources: 2,
        })
    );
    assert!(node.history_state.is_none());
    assert_eq!(node.revision, 100);
    let decoded: NodeFreshness =
        serde_json::from_str(&serde_json::to_string(&node).unwrap()).unwrap();
    assert_eq!(decoded.source_coverage, node.source_coverage);
    assert!(
        serde_json::from_str::<NodeFreshness>(&response.replace("incomplete", "invented")).is_err()
    );
}

#[tokio::test]
async fn context_deadline_preserves_completed_evidence_without_waiting_for_every_wave() {
    use context_batch::view;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::time::Instant;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = SharedConfig {
        group_id: "test".into(),
        node_id: "local".into(),
        api_url: format!("http://{}", listener.local_addr().unwrap()),
        token_env: "HOME".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    let dropped = Arc::new(AtomicBool::new(false));
    let server_dropped = Arc::clone(&dropped);
    let server = tokio::spawn(async move {
        use axum::Router;
        axum::serve(
            listener,
            Router::new()
                .route("/v1/contexts", axum::routing::post(view))
                .layer(
                    tower_http::compression::CompressionLayer::new()
                        .quality(tower_http::CompressionLevel::Fastest),
                )
                .with_state(server_dropped),
        )
        .await
        .unwrap();
    });
    let hits = (0..24)
        .map(|index| SearchHit {
            id: if index == 0 {
                "fast".into()
            } else {
                format!("slow-{index}")
            },
            chat_id: "thread".into(),
            provider: crate::provider::Provider::Codex,
            turn_id: None,
            role: crate::role::Role::User,
            sequence: None,
            content: "cache the model".into(),
            chapter: None,
            copies: Vec::new(),
            created_at: None,
            metadata: crate::search_results::ChatMetadata::default(),
            lexical_score: Some(1.0),
            lookup: None,
            lexical_match: None,
            semantic_score: None,
            fusion_score: 1.0,
            rerank_score: None,
            node_id: Some("remote".into()),
        })
        .collect::<Vec<_>>();
    let started = Instant::now();
    let (documents, error) = context_documents(&config, "cache", &hits).await.unwrap();
    assert!(started.elapsed() < CONTEXT_DEADLINE + Duration::from_secs(1));
    assert!(error.unwrap().contains("deadline"));
    assert_eq!(documents.len(), 1);
    assert!(documents[&("remote".into(), "fast".into())].contains("keep the worker warm"));
    tokio::time::timeout(crate::test_support::HANG_GUARD, async {
        while !dropped.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("HTTP cancellation must drain the pending server stream");
    server.abort();
}

#[tokio::test]
async fn interactive_request_timeout_does_not_inherit_the_upload_budget() {
    use axum::{Json, Router};
    async fn stalled() -> Json<protocol::Candidates> {
        std::future::pending().await
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = SharedConfig {
        group_id: "test".into(),
        node_id: "local".into(),
        api_url: format!("http://{}", listener.local_addr().unwrap()),
        token_env: "HOME".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().route("/v1/search", axum::routing::post(stalled)),
        )
        .await
        .unwrap();
    });
    let started = std::time::Instant::now();
    let query = protocol::Search {
        intent: crate::views::exact::Intent::RelatedDiscussion,
        match_mode: crate::views::matching::Mode::Strict,
        vector_policy: None,
        unit: SearchUnit::Chats,
        query: "cache".into(),
        generation: "test".into(),
        vector: Vec::new(),
        provider: None,
        days: None,
        exclude_self: true,
        filter: None,
    };
    let error = post::<protocol::Candidates>(&config, Endpoint::Search, &query)
        .await
        .unwrap_err();
    server.abort();
    assert!(started.elapsed() < Endpoint::Search.timeout() + Duration::from_secs(1));
    assert!(error.error.message.contains("did not answer in time"));
}

/// One request the pooled-connection test's server received.
#[derive(Clone)]
struct PoolRequest {
    peer: std::net::SocketAddr,
    method: axum::http::Method,
    headers: axum::http::HeaderMap,
}

#[tokio::test]
async fn http_pool_reuses_connections_without_caching_node_credentials() {
    use axum::extract::{ConnectInfo, State};
    use axum::http::{HeaderMap, Method};
    use axum::{Json, Router};
    use std::net::SocketAddr;
    use std::sync::{Arc, Mutex};

    async fn capture(
        State(received): State<Arc<Mutex<Vec<PoolRequest>>>>,
        ConnectInfo(peer): ConnectInfo<SocketAddr>,
        method: Method,
        headers: HeaderMap,
        _body: axum::body::Bytes,
    ) -> Json<serde_json::Value> {
        received.lock().unwrap().push(PoolRequest {
            peer,
            method,
            headers,
        });
        Json(serde_json::json!({
            "ok": true,
            "counts": {"chats": 0, "messages": 0, "searchable_messages": 0, "embeddings": 0},
            "revision": 1, "removed_messages": 0, "purged_chats": 0
        }))
    }
    let received = Arc::new(Mutex::new(Vec::<PoolRequest>::new()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let router = Router::new().fallback(capture).with_state(received.clone());
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    // Existing environment values avoid process-global mutation in parallel tests.
    let mut config = SharedConfig {
        group_id: "first-group".into(),
        node_id: "first-node".into(),
        api_url: format!("http://{address}/"),
        token_env: "HOME".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    let first_token = std::env::var(&config.token_env).unwrap();
    assert_eq!(
        get::<serde_json::Value>(&config, Endpoint::Freshness)
            .await
            .unwrap()["ok"],
        true
    );
    assert_eq!(
        post::<serde_json::Value>(&config, Endpoint::Search, &serde_json::json!({}))
            .await
            .unwrap()["ok"],
        true
    );
    // Ingestion shares the same authenticated pooled transport.
    assert_eq!(
        post::<serde_json::Value>(&config, Endpoint::Ingestion, &serde_json::json!({}))
            .await
            .unwrap()["ok"],
        true
    );
    // Change identities on the same pooled transport, including which token to read.
    config.group_id = "second-group".into();
    config.node_id = "second-node".into();
    // Any variable every platform sets (Windows has no USER); tests cannot set one.
    config.token_env = "MASH_TEST_API_TOKEN".into();
    let second_token = std::env::var(&config.token_env).unwrap();
    assert_eq!(
        get::<serde_json::Value>(&config, Endpoint::Freshness)
            .await
            .unwrap()["ok"],
        true
    );
    let requests = received.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(requests.iter().all(|r| r.peer == requests[0].peer));
    assert_eq!(requests[0].method, Method::GET);
    assert_eq!(requests[1].method, Method::POST);
    assert_eq!(requests[2].method, Method::POST);
    assert_eq!(requests[2].headers["content-type"], "application/json");
    for request in &requests[..3] {
        assert_eq!(
            request.headers["authorization"],
            format!("Bearer {first_token}")
        );
        assert_eq!(request.headers["x-mash-group"], "first-group");
        assert_eq!(request.headers["x-mash-node"], "first-node");
    }
    assert_eq!(
        requests[3].headers["authorization"],
        format!("Bearer {second_token}")
    );
    assert_eq!(requests[3].headers["x-mash-group"], "second-group");
    assert_eq!(requests[3].headers["x-mash-node"], "second-node");
    drop(requests);
    server.abort();
}

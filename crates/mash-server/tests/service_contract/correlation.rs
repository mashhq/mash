use super::*;
use mash_search::observability::http::{HEADER, TraceId};
use serde::Deserialize;
use std::collections::HashSet;
use tracing::instrument::WithSubscriber;

#[derive(Deserialize)]
struct TraceEvent {
    fields: TraceFields,
    span: Option<TraceSpan>,
}

#[derive(Deserialize)]
struct TraceFields {
    message: String,
}

#[derive(Deserialize)]
struct TraceSpan {
    name: String,
    trace_id: Option<String>,
    status: Option<u16>,
    outcome: Option<String>,
}

// Actual client transport and authenticated production routing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires current server binary and disposable PostgreSQL/Qdrant"]
async fn concurrent_http_calls_correlate_failures_and_bound_untrusted_metadata() {
    let (bytes, dispatcher) = mash_search::observability::test_support::capture();
    let service = Service::traced();
    let url = format!("{}/v1/missing?query-canary", service.url());
    let client = reqwest::Client::builder()
        .default_headers(super::fixture::client_headers())
        .build()
        .unwrap();
    let call = |token| {
        mash_protocol::shared::client::response::<serde_json::Value>(
            client.get(&url).bearer_auth(token),
            mash_protocol::shared::client::Endpoint::Freshness,
        )
        .with_subscriber(dispatcher.clone())
    };
    let (authorized, unauthorized) = tokio::join!(call(FIRST), call("credential-canary"));
    assert!(authorized.is_err());
    assert!(unauthorized.is_err());

    // Disabled client tracing sends no ID: the tracing server creates its own.
    assert!(
        mash_protocol::shared::client::response::<serde_json::Value>(
            client.get(&url).bearer_auth(FIRST),
            mash_protocol::shared::client::Endpoint::Freshness,
        )
        .with_subscriber(tracing::subscriber::NoSubscriber::default())
        .await
        .is_err()
    );
    for value in [
        "header-secret-canary".to_string(),
        "f".repeat(4096),
        "A".repeat(32),
    ] {
        assert_eq!(
            client
                .get(&url)
                .bearer_auth(FIRST)
                .header(HEADER, value)
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND
        );
    }
    let duplicate = "1".repeat(32);
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(FIRST)
            .header(HEADER, &duplicate)
            .header(HEADER, &duplicate)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    // stderr is drained on a dedicated thread, so wait for all completed spans.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while service
        .logs()
        .lines()
        .filter(|line| line.contains("http_request") && line.contains("close"))
        .count()
        < 7
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "missing server traces"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    let output = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    let output = format!("{output}\n{}", service.logs());
    assert_correlated_traces(&output, &duplicate);
    service.cleanup().await;
}

fn assert_correlated_traces(output: &str, duplicate: &str) {
    for secret in [
        FIRST,
        "credential-canary",
        "query-canary",
        "header-secret-canary",
        "group-canary",
        "node-canary",
        duplicate,
    ] {
        assert!(!output.contains(secret), "leaked {secret}");
    }
    let spans: Vec<TraceSpan> = output
        .lines()
        .filter_map(|line| serde_json::from_str::<TraceEvent>(line).ok())
        .filter(|event| event.fields.message == "close")
        .filter_map(|event| event.span)
        .collect();
    let clients: Vec<_> = spans
        .iter()
        .filter(|span| span.name == "shared_http_request")
        .collect();
    let servers: Vec<_> = spans
        .iter()
        .filter(|span| span.name == "http_request")
        .collect();
    assert_eq!(clients.len(), 2);
    assert_eq!(servers.len(), 7);
    assert_ne!(clients[0].trace_id, clients[1].trace_id);
    let ids: HashSet<_> = servers
        .iter()
        .map(|span| {
            let id = span.trace_id.as_deref().unwrap();
            assert!(TraceId::parse(id.as_bytes()).is_some());
            id
        })
        .collect();
    assert_eq!(ids.len(), servers.len());
    for client in clients {
        assert_eq!(client.outcome.as_deref(), Some("error"));
        let peer = servers
            .iter()
            .find(|server| server.trace_id == client.trace_id)
            .unwrap();
        assert_eq!(peer.status, client.status);
        assert!(matches!(client.status, Some(401 | 404)));
    }
}

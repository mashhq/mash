use super::*;
use axum::{Router, extract::State, http::StatusCode, routing::any};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

struct Replies {
    calls: AtomicUsize,
    failures: usize,
    status: StatusCode,
}
#[derive(Debug, serde::Deserialize)]
struct Reply {
    value: u32,
}

#[tokio::test]
async fn oversized_authorization_body_is_bounded_before_stream_completion() {
    use futures_util::StreamExt;
    let app = Router::new().route(
        "/freshness",
        any(|| async {
            let first = futures_util::stream::once(async {
                Ok::<_, std::io::Error>("private-credential-canary".repeat(4000))
            });
            let body = axum::body::Body::from_stream(first.chain(futures_util::stream::pending()));
            (StatusCode::UNAUTHORIZED, body)
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/freshness", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let error = tokio::time::timeout(
        Duration::from_secs(2),
        response::<Reply>(reqwest::Client::new().get(url), Endpoint::Freshness),
    )
    .await
    .expect("an oversized body is refused before waiting for its end")
    .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::SharedIndex);
    assert!(!error.error.retryable);
    assert!(
        !serde_json::to_string(&error)
            .unwrap()
            .contains("private-credential-canary")
    );
    server.abort();
}

#[tokio::test]
async fn incompatible_service_schema_is_terminal_and_omits_remote_details() {
    for (status, oversized) in [
        (StatusCode::BAD_REQUEST, false),
        (StatusCode::CONFLICT, false),
        (StatusCode::SERVICE_UNAVAILABLE, false),
        (StatusCode::BAD_REQUEST, true),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let captured = calls.clone();
        let detail = if oversized {
            "private-canary".repeat(2000)
        } else {
            "private-canary".into()
        };
        let error = serde_json::to_string(&AppError::new(
            5,
            crate::ErrorKind::SchemaIncompatible,
            detail,
            true,
        ))
        .unwrap();
        let app = Router::new().route(
            "/search",
            any(move || {
                captured.fetch_add(1, Ordering::SeqCst);
                let body = error.clone();
                async move { (status, body) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/search", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let error = response::<Reply>(reqwest::Client::new().post(url).json(&42), Endpoint::Search)
            .await
            .unwrap_err();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(
            !serde_json::to_string(&error)
                .unwrap()
                .contains("private-canary")
        );
        assert!(!error.error.retryable);
        if oversized {
            assert_eq!(error.error.kind, crate::ErrorKind::SharedIndex);
        } else {
            assert_eq!(error.error.kind, crate::ErrorKind::SchemaIncompatible);
            assert!(
                error
                    .error
                    .message
                    .contains("Mash MCP sessions use the upgraded Mash")
            );
            assert!(error.error.database.is_none());
        }
        server.abort();
    }
}
async fn reply(State(state): State<Arc<Replies>>) -> (StatusCode, &'static str) {
    if state.calls.fetch_add(1, Ordering::SeqCst) < state.failures {
        return (state.status, "{}");
    }
    (StatusCode::OK, r#"{"value":42}"#)
}
async fn fixture(
    status: StatusCode,
    failures: usize,
) -> (String, Arc<Replies>, tokio::task::JoinHandle<()>) {
    let state = Arc::new(Replies {
        calls: AtomicUsize::new(0),
        failures,
        status,
    });
    let app = Router::new()
        .route("/plan", any(reply))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/plan", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, state, server)
}

#[tokio::test]
async fn busy_publication_negotiation_retries_and_streams_waiting_progress() {
    let (url, state, server) = fixture(StatusCode::SERVICE_UNAVAILABLE, 1).await;
    let (sink, mut progress) = tokio::sync::mpsc::channel(4);
    let result: Reply = crate::progress::scope(
        sink,
        response(reqwest::Client::new().get(url), Endpoint::Freshness),
    )
    .await
    .unwrap();
    assert_eq!(result.value, 42);
    assert_eq!(state.calls.load(Ordering::SeqCst), 2);
    assert_eq!(
        progress.try_recv().unwrap().phase,
        crate::progress::Phase::SharedWaiting
    );
    server.abort();
}

#[tokio::test]
async fn search_revision_conflicts_retry_once_without_indexing_progress() {
    for failures in [1, usize::MAX] {
        let (url, state, server) = fixture(StatusCode::CONFLICT, failures).await;
        let (sink, mut progress) = tokio::sync::mpsc::channel(4);
        let result = crate::progress::scope(
            sink,
            response::<Reply>(reqwest::Client::new().post(url).json(&42), Endpoint::Search),
        )
        .await;
        assert_eq!(state.calls.load(Ordering::SeqCst), 2);
        assert!(progress.try_recv().is_err());
        if failures == 1 {
            assert_eq!(result.unwrap().value, 42);
        } else {
            let error = result.unwrap_err();
            assert!(error.error.retryable);
            assert!(error.error.message.contains("retry the search"));
        }
        server.abort();
    }
}

#[tokio::test]
async fn mutation_posts_and_authorization_failures_are_never_replayed() {
    for (endpoint, status) in [
        (Endpoint::Ingestion, StatusCode::SERVICE_UNAVAILABLE),
        (Endpoint::Ingestion, StatusCode::CONFLICT),
        (Endpoint::Search, StatusCode::SERVICE_UNAVAILABLE),
        (Endpoint::Search, StatusCode::UNAUTHORIZED),
        (Endpoint::Freshness, StatusCode::UNAUTHORIZED),
    ] {
        let (url, state, server) = fixture(status, usize::MAX).await;
        let request = if matches!(endpoint, Endpoint::Freshness) {
            reqwest::Client::new().get(url)
        } else {
            reqwest::Client::new().post(url)
        };
        let error = response::<Reply>(request, endpoint).await.unwrap_err();
        assert_eq!(state.calls.load(Ordering::SeqCst), 1);
        assert_eq!(error.error.retryable, status != StatusCode::UNAUTHORIZED);
        if status == StatusCode::SERVICE_UNAVAILABLE {
            assert!(error.error.message.contains("`mash status`"));
            assert!(error.error.message.contains("phase and progress"));
        }
        server.abort();
    }
}

#[tokio::test]
async fn search_reports_an_uncertified_index_apart_from_service_admission() {
    let stale = protocol::SEARCH_INDEX_STALE;
    for (remote, expected) in [
        (stale, "search index is stale"),
        ("Mash service mutation capacity is busy; retry later", BUSY),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let body = serde_json::to_string(&AppError::shared(remote)).unwrap();
        let app = Router::new().route(
            "/search",
            any(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                let body = body.clone();
                async move { (StatusCode::SERVICE_UNAVAILABLE, body) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/search", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let error = response::<Reply>(reqwest::Client::new().post(url), Endpoint::Search)
            .await
            .unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::SharedIndex);
        assert!(error.error.message.contains(expected), "{error:?}");
        assert!(error.error.retryable);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(busy(&error), remote != stale);
        server.abort();
    }
}

#[tokio::test]
async fn cancelling_busy_negotiation_releases_bulk_capacity() {
    static CAPACITY: Admission = Admission::new(8, 1);
    let (url, state, server) = fixture(StatusCode::SERVICE_UNAVAILABLE, usize::MAX).await;
    let (sink, mut events) = tokio::sync::mpsc::channel(4);
    let mut call = Box::pin(crate::progress::scope(
        sink,
        response_admitted::<Reply>(
            reqwest::Client::new().get(url),
            Endpoint::Freshness,
            &CAPACITY,
        ),
    ));
    tokio::time::timeout(crate::test_support::HANG_GUARD, async {
        tokio::select! {
            _ = &mut call => panic!("busy negotiation unexpectedly completed"),
            event = events.recv() => assert_eq!(
                event.unwrap().phase,
                crate::progress::Phase::SharedWaiting,
            ),
        }
    })
    .await
    .unwrap();
    drop(call);
    assert_eq!(state.calls.load(Ordering::SeqCst), 1);
    assert_eq!(CAPACITY.bulk.available_permits(), 1);
    assert_eq!(CAPACITY.interactive.available_permits(), 8);
    server.abort();
}

#[tokio::test]
async fn query_budget_errors_preserve_guidance_without_exposing_arbitrary_responses() {
    use axum::routing::post;
    let budget = crate::shared::EXACT_SEARCH_BUDGET_ERROR;
    let old_budget =
        "exact query exceeded the shared search budget; narrow the query or metadata filters";
    for (body, expected) in [
        (
            serde_json::to_string(&AppError::usage(budget)).unwrap(),
            Some(budget),
        ),
        (
            serde_json::to_string(&AppError::usage(old_budget)).unwrap(),
            Some(budget),
        ),
        (
            serde_json::to_string(&AppError::usage("PRIVATE-SERVER-TEXT")).unwrap(),
            None,
        ),
        (
            serde_json::to_string(&AppError::shared(budget)).unwrap(),
            None,
        ),
        ("PRIVATE-PROXY-TEXT".repeat(4096), None),
    ] {
        let app = Router::new().route(
            "/search",
            post(move || {
                let body = body.clone();
                async move { (StatusCode::BAD_REQUEST, body) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/search", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let error = response::<Reply>(reqwest::Client::new().post(url), Endpoint::Search)
            .await
            .unwrap_err();
        if let Some(message) = expected {
            assert_eq!(error.error.kind, crate::ErrorKind::Usage);
            assert_eq!(error.error.message, message);
            assert_eq!(error.code, 2);
        } else {
            assert_eq!(error.error.kind, crate::ErrorKind::SharedIndex);
            assert_eq!(
                error.error.message,
                "Mash service rejected invalid or oversized data"
            );
        }
        assert!(!error.error.retryable);
        server.abort();
    }
}

#[tokio::test]
async fn a_refused_move_confirm_is_a_conflict_sent_once() {
    let (url, state, server) = fixture(StatusCode::CONFLICT, usize::MAX).await;
    let error = response::<Reply>(
        reqwest::Client::new().post(url).json(&42),
        Endpoint::RecordMove,
    )
    .await
    .unwrap_err();
    assert_eq!(state.calls.load(Ordering::SeqCst), 1);
    assert_eq!(error.error.kind, crate::ErrorKind::Conflict);
    assert!(!error.error.retryable);
    assert!(error.error.message.contains("preview it again"));
    server.abort();
}

#[tokio::test]
async fn a_statement_stopped_at_its_limit_is_named_apart_from_an_unavailable_service() {
    for (sqlstate, expected) in [("57014", STATEMENT_LIMIT), ("53300", UNAVAILABLE)] {
        let body = serde_json::to_string(&AppError::new(
            5,
            crate::ErrorKind::Database,
            format!("history database request failed (SQLSTATE {sqlstate})"),
            false,
        ))
        .unwrap();
        let app = Router::new().route(
            "/ingestion",
            any(move || {
                let body = body.clone();
                async move { (StatusCode::SERVICE_UNAVAILABLE, body) }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/ingestion", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let error = response::<Reply>(reqwest::Client::new().post(url), Endpoint::Ingestion)
            .await
            .unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::SharedIndex);
        assert_eq!(error.error.message, expected);
        // Either way the queued upload is sent again on a later pass.
        assert!(error.error.retryable);
        server.abort();
    }
}

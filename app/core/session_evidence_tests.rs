use super::{Bound, wait_for_owner};
use crate::core::{Operation, Request, Response, execute, service_tests::paths};
use crate::records::{
    self,
    citation::{Problem, Refusal},
};
use crate::{AppError, ErrorKind};
use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

fn receipt() -> records::Receipt {
    serde_json::from_value(json!({"record_id": "record/a/1", "revision": 1, "related": null}))
        .unwrap()
}

const SHORT: Bound = Bound {
    total: Duration::from_secs(10),
    interval: Duration::from_secs(1),
};

fn deadline() -> tokio::time::Instant {
    tokio::time::Instant::now() + SHORT.total
}

#[tokio::test(start_paused = true)]
async fn waiting_for_the_queue_owner_resends_until_the_session_is_published() {
    let sent = AtomicUsize::new(0);
    let result = wait_for_owner(
        Refusal::new(0, Problem::SessionNotIndexed),
        deadline(),
        SHORT,
        || async {
            match sent.fetch_add(1, Ordering::SeqCst) {
                0 => Err(Refusal::new(0, Problem::SessionNotIndexed).error()),
                1 => Err(Refusal::new(0, Problem::QuoteNotInSession).error()),
                _ => Ok(receipt()),
            }
        },
    )
    .await
    .unwrap();
    assert_eq!(result.record_id, "record/a/1");
    assert_eq!(sent.load(Ordering::SeqCst), 3);
}

#[tokio::test(start_paused = true)]
async fn waiting_stops_at_another_refusal_and_at_its_bound() {
    let sent = AtomicUsize::new(0);
    let error = wait_for_owner(
        Refusal::new(0, Problem::SessionNotIndexed),
        deadline(),
        SHORT,
        || async {
            sent.fetch_add(1, Ordering::SeqCst);
            Err::<records::Receipt, _>(Refusal::new(1, Problem::OutsideScope).error())
        },
    )
    .await
    .unwrap_err();
    assert_eq!(sent.load(Ordering::SeqCst), 1);
    assert_eq!(
        Refusal::read(&error),
        Some(Refusal::new(1, Problem::OutsideScope))
    );

    let started = tokio::time::Instant::now();
    let sent = AtomicUsize::new(0);
    let error = wait_for_owner(
        Refusal::new(2, Problem::SessionNotIndexed),
        deadline(),
        SHORT,
        || async {
            sent.fetch_add(1, Ordering::SeqCst);
            Err::<records::Receipt, _>(Refusal::new(2, Problem::QuoteNotInSession).error())
        },
    )
    .await
    .unwrap_err();
    assert_eq!(sent.load(Ordering::SeqCst), 10);
    assert!(started.elapsed() <= SHORT.total);
    assert_eq!(error.error.kind, ErrorKind::IndexBusy);
    assert!(error.error.retryable);
    let message = &error.error.message;
    assert!(message.starts_with("evidence 3: no message of the cited session"));
    assert!(message.contains("owns this machine's upload queue"));
    assert!(message.contains("after 10 seconds"));
    assert!(message.contains("message_id"));
}

fn mutation() -> Operation {
    Operation::RecordMutation(
        serde_json::from_value(json!({
            "operation_id": "save",
            "change": {
                "action": "create",
                "scope": {"kind": "personal"},
                "body": {
                    "statement": "Staging resets on Mondays",
                    "review": "established",
                    "details": {"kind": "note", "state": "active"},
                    "recorded_by": "test"
                },
                "evidence": [{
                    "session_id": "live-session",
                    "quote": "note that staging resets on Mondays",
                    "purpose": "endorsement",
                    "expected_fingerprint": null
                }]
            }
        }))
        .unwrap(),
    )
}

/// The service answers a session citation with `refusals` refusals that
/// the session is not indexed yet, then saves the record.
async fn service(
    refusals: usize,
) -> (
    tokio::task::JoinHandle<()>,
    std::net::SocketAddr,
    Arc<AtomicUsize>,
) {
    let sent = Arc::new(AtomicUsize::new(0));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = Router::new()
        .route(
            "/v1/records/mutate",
            post(
                move |State(sent): State<Arc<AtomicUsize>>, Json(_): Json<Value>| async move {
                    if sent.fetch_add(1, Ordering::SeqCst) < refusals {
                        let refused: AppError = Refusal::new(0, Problem::SessionNotIndexed).error();
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(serde_json::to_value(refused).unwrap()),
                        );
                    }
                    (
                        StatusCode::OK,
                        Json(json!({"record_id": "record/a/1", "revision": 1, "related": null})),
                    )
                },
            ),
        )
        .with_state(sent.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (server, address, sent)
}

/// A session already published needs no indexing: the change goes straight
/// to the service, and this machine never opens its upload queue.
#[tokio::test]
async fn a_published_session_citation_saves_without_indexing() {
    let (server, address, sent) = service(0).await;
    let root = tempfile::tempdir().unwrap();
    let result = execute(Request {
        paths: paths(root.path(), address),
        operation: mutation(),
    })
    .await
    .unwrap();
    assert!(matches!(result, Response::RecordMutation(_)));
    assert_eq!(sent.load(Ordering::SeqCst), 1);
    assert!(!root.path().join("ingestion").exists());
    server.abort();
}

/// While another process (the index watcher) owns the upload queue, a
/// session citation does not fail on the queue: it waits for that owner to
/// publish the session and saves once the service finds the quote.
#[tokio::test]
async fn a_session_citation_waits_for_the_watcher_that_owns_the_upload_queue() {
    let (server, address, sent) = service(1).await;
    let root = tempfile::tempdir().unwrap();
    let queue =
        mash_protocol::delivery::Queue::open(&root.path().join("ingestion"), "watcher").unwrap();
    // The queue's owner is a watcher, which leads with this lock.
    let mut lock = std::fs::canonicalize(root.path().join("ingestion"))
        .unwrap()
        .into_os_string();
    lock.push(".watch-lock");
    let leader =
        mash_model::file_lock::FileLock::try_exclusive(std::fs::File::create(lock).unwrap())
            .unwrap()
            .unwrap();
    let (progress, mut events) = tokio::sync::mpsc::channel(64);
    let result = crate::progress::scope(
        progress,
        execute(Request {
            paths: paths(root.path(), address),
            operation: mutation(),
        }),
    )
    .await
    .unwrap();
    assert!(matches!(result, Response::RecordMutation(_)));
    assert_eq!(sent.load(Ordering::SeqCst), 2);
    assert!(
        root.path().join(crate::watch::request::NAME).is_file(),
        "the save asks the watcher for a pass now"
    );
    events.close();
    let mut phases = Vec::new();
    while let Some(event) = events.recv().await {
        phases.push(event.phase);
    }
    assert_eq!(
        phases,
        [crate::progress::Phase::WaitingForIndex],
        "a client asking for progress hears that the save waits"
    );
    drop(leader);
    drop(queue);
    server.abort();
}

/// A quote the service cannot find in the cited message is a usage error
/// naming the evidence item, not a conflict about revisions.
#[tokio::test]
async fn a_quote_refusal_names_its_evidence_item() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = Router::new().route(
        "/v1/records/mutate",
        post(|| async {
            let refused = Refusal::new(1, Problem::QuoteNotInMessage).error();
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::to_value(refused).unwrap()),
            )
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let root = tempfile::tempdir().unwrap();
    let mut operation = mutation();
    if let Operation::RecordMutation(request) = &mut operation
        && let records::Change::Create { evidence, .. } = &mut request.change
    {
        evidence[0].session_id = None;
        evidence[0].message_id = "message".into();
    }
    let error = execute(Request {
        paths: paths(root.path(), address),
        operation,
    })
    .await
    .unwrap_err();
    assert_eq!(error.error.kind, ErrorKind::Usage);
    assert!(
        error
            .error
            .message
            .starts_with("evidence 2: the quote is not in the cited message"),
        "{}",
        error.error.message
    );
    server.abort();
}

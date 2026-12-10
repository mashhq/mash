use super::*;
use axum::{Router, extract::State, http::StatusCode, routing::post};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Server {
    received: Vec<Upload>,
    lose_ack: bool,
    reject_source: bool,
    /// Answer busy this many times before looking at the upload.
    busy: usize,
    /// How many uploads changed history: a resent one must not.
    applied: usize,
}

/// What the service answers when its mutation capacity is taken.
fn busy() -> (StatusCode, String) {
    let error = AppError::shared("Mash service mutation capacity is busy; retry later");
    (
        StatusCode::SERVICE_UNAVAILABLE,
        serde_json::to_string(&error).unwrap(),
    )
}

async fn receive(
    State(state): State<Arc<Mutex<Server>>>,
    axum::Json(upload): axum::Json<Upload>,
) -> (StatusCode, String) {
    let mut state = state.lock().unwrap();
    if state.busy > 0 {
        state.busy -= 1;
        return busy();
    }
    // Receipt replay: a sequence already received changes nothing again.
    if !state
        .received
        .iter()
        .any(|seen| seen.sequence == upload.sequence && seen.digest == upload.digest)
    {
        state.applied += 1;
    }
    let receipt = Receipt {
        instance: upload.instance.clone(),
        sequence: upload.sequence,
        digest: upload.digest.clone(),
        history_revision: 10,
        outcome: if state.reject_source {
            mash_silver::ingestion::Outcome::Rejected {
                message: "conflicting source contribution".into(),
            }
        } else {
            mash_silver::ingestion::Outcome::Applied
        },
    };
    state.received.push(upload);
    if std::mem::take(&mut state.lose_ack) {
        return busy();
    }
    (StatusCode::OK, serde_json::to_string(&receipt).unwrap())
}

#[tokio::test]
async fn ingestion_transport_acknowledges_durable_rejection_after_lost_response() {
    let state = Arc::new(Mutex::new(Server {
        lose_ack: true,
        reject_source: true,
        ..Default::default()
    }));
    let app = Router::new()
        .route("/v1/ingestion", post(receive))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = SharedConfig {
        group_id: "group".into(),
        node_id: "machine".into(),
        api_url: format!("http://{}", listener.local_addr().unwrap()),
        token_env: "MASH_TEST_API_TOKEN".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    queue
        .enqueue(
            [Ok(mash_silver::ingestion::Command::CommitSource {
                attempt: "rejected".into(),
                messages: 0,
            })],
            None,
        )
        .unwrap();
    assert!(drain_with(&config, queue, Patience::NONE).await.is_err());
    let queue = Queue::open(dir.path(), "target").unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 1);
    let Err(error) = drain(&config, queue).await else {
        panic!("a rejected source must be reported");
    };
    assert!(error.error.message.contains("Repair the source"));
    let queue = Queue::open(dir.path(), "target").unwrap();
    assert!(queue.front().unwrap().is_none());
    let received = &state.lock().unwrap().received;
    assert_eq!(received.len(), 2);
    assert_eq!(received[0].digest, received[1].digest);
    assert_eq!(received[0].sequence, received[1].sequence);
    server.abort();
}

#[tokio::test]
async fn ingestion_transport_keeps_unknown_outcome_and_replays_identical_command() {
    let state = Arc::new(Mutex::new(Server {
        lose_ack: true,
        ..Default::default()
    }));
    let app = Router::new()
        .route("/v1/ingestion", post(receive))
        .with_state(state.clone());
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
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    queue
        .enqueue(
            [Ok(mash_silver::ingestion::Command::FinishScan {
                scan: "scan".into(),
                complete: true,
            })],
            None,
        )
        .unwrap();
    assert!(drain_with(&config, queue, Patience::NONE).await.is_err());
    assert_eq!(state.lock().unwrap().received.len(), 1);
    let queue = Queue::open(dir.path(), "target").unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 1);
    let queue = drain(&config, queue).await.unwrap();
    assert!(queue.front().unwrap().is_none());
    let received = &state.lock().unwrap().received;
    assert_eq!(received.len(), 2);
    assert_eq!(received[0].digest, received[1].digest);
    assert_eq!(received[0].sequence, received[1].sequence);
    server.abort();
}

fn serve(state: Arc<Mutex<Server>>) -> (SharedConfig, tokio::task::JoinHandle<()>) {
    let app = Router::new()
        .route("/v1/ingestion", post(receive))
        .with_state(state);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    let config = SharedConfig {
        group_id: "group".into(),
        node_id: "machine".into(),
        api_url: format!("http://{address}"),
        token_env: "MASH_TEST_API_TOKEN".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    (
        config,
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }),
    )
}

fn finish_scan(dir: &std::path::Path) -> Queue {
    let mut queue = Queue::open(dir, "target").unwrap();
    queue
        .enqueue(
            [Ok(mash_silver::ingestion::Command::FinishScan {
                scan: "scan".into(),
                complete: true,
            })],
            None,
        )
        .unwrap();
    queue
}

const BRIEF: Patience = Patience {
    first: Duration::from_millis(5),
    longest: Duration::from_millis(20),
    total: Duration::from_secs(5),
};

#[tokio::test]
async fn ingestion_waits_for_a_busy_service_and_sends_the_command_once() {
    let state = Arc::new(Mutex::new(Server {
        busy: 3,
        ..Default::default()
    }));
    let (config, server) = serve(state.clone());
    let dir = tempfile::tempdir().unwrap();
    let queue = drain_with(&config, finish_scan(dir.path()), BRIEF)
        .await
        .unwrap();
    assert!(queue.front().unwrap().is_none());
    let state = state.lock().unwrap();
    assert_eq!((state.busy, state.received.len(), state.applied), (0, 1, 1));
    server.abort();
}

#[tokio::test]
async fn a_busy_answer_after_a_commit_is_resolved_from_the_receipt_without_a_second_write() {
    // The service applied the command, then answered busy (a lost response).
    let state = Arc::new(Mutex::new(Server {
        lose_ack: true,
        ..Default::default()
    }));
    let (config, server) = serve(state.clone());
    let dir = tempfile::tempdir().unwrap();
    let queue = drain_with(&config, finish_scan(dir.path()), BRIEF)
        .await
        .unwrap();
    assert!(queue.front().unwrap().is_none());
    let state = state.lock().unwrap();
    assert_eq!(state.received.len(), 2, "resent once");
    assert_eq!(state.received[0].digest, state.received[1].digest);
    assert_eq!(state.applied, 1, "and written once");
    server.abort();
}

#[tokio::test]
async fn a_service_busy_past_the_deadline_ends_the_pass_with_the_command_still_queued() {
    let state = Arc::new(Mutex::new(Server {
        busy: usize::MAX,
        ..Default::default()
    }));
    let (config, server) = serve(state.clone());
    let dir = tempfile::tempdir().unwrap();
    let patience = Patience {
        total: Duration::from_millis(60),
        ..BRIEF
    };
    let Err(error) = drain_with(&config, finish_scan(dir.path()), patience).await else {
        panic!("a service busy past the deadline ends the pass");
    };
    assert_eq!(error.error.kind, crate::ErrorKind::SharedIndex);
    assert!(error.error.retryable);
    assert!(error.error.message.contains("mutation capacity is busy"));
    assert!(
        error.error.message.contains("run `mash index` again"),
        "{}",
        error.error.message
    );
    assert!(state.lock().unwrap().received.is_empty());
    let queue = Queue::open(dir.path(), "target").unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 1);
    server.abort();
}

#[tokio::test]
async fn a_refused_upload_is_not_resent() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = calls.clone();
    let app = Router::new().route(
        "/v1/ingestion",
        post(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async { (StatusCode::UNPROCESSABLE_ENTITY, String::new()) }
        }),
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
    let dir = tempfile::tempdir().unwrap();
    let Err(error) = drain_with(&config, finish_scan(dir.path()), BRIEF).await else {
        panic!("a refused upload ends the pass");
    };
    assert!(!error.error.retryable);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    server.abort();
}

#[tokio::test]
async fn a_bare_unavailable_answer_is_not_taken_for_a_busy_service() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = calls.clone();
    let app = Router::new().route(
        "/v1/ingestion",
        post(move || {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async { (StatusCode::SERVICE_UNAVAILABLE, String::new()) }
        }),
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
    let dir = tempfile::tempdir().unwrap();
    let Err(error) = drain_with(&config, finish_scan(dir.path()), BRIEF).await else {
        panic!("a service that is down ends the pass");
    };
    assert!(error.error.retryable);
    assert!(error.error.message.contains("is unavailable"));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    server.abort();
}

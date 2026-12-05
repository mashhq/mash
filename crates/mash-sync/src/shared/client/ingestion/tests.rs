use super::*;
use axum::{Router, extract::State, http::StatusCode, routing::post};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Server {
    received: Vec<Upload>,
    lose_ack: bool,
}

async fn receive(
    State(state): State<Arc<Mutex<Server>>>,
    axum::Json(upload): axum::Json<Upload>,
) -> (StatusCode, String) {
    let mut state = state.lock().unwrap();
    let receipt = Receipt {
        instance: upload.instance.clone(),
        sequence: upload.sequence,
        digest: upload.digest.clone(),
        history_revision: 10,
    };
    state.received.push(upload);
    if std::mem::take(&mut state.lose_ack) {
        return (StatusCode::SERVICE_UNAVAILABLE, String::new());
    }
    (StatusCode::OK, serde_json::to_string(&receipt).unwrap())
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
        token_env: "PATH".into(),
        publication_redaction: crate::redaction::Policy::ON,
        unshared: Vec::new(),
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
    assert!(drain(&config, queue).await.is_err());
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

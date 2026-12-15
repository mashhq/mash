//! A memory save that indexes its session first reports progress to a client
//! that asked for it, before the result.
use super::*;
use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use mash_app::records::citation::{Problem, Refusal};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Refuses the first save as citing a session not yet in history, then saves.
fn service(sent: Arc<AtomicUsize>) -> Router {
    Router::new()
        .route(
            "/v1/records/mutate",
            post(
                |State(sent): State<Arc<AtomicUsize>>, Json(_): Json<serde_json::Value>| async move {
                    if sent.fetch_add(1, Ordering::SeqCst) == 0 {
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
        .with_state(sent)
}

#[tokio::test]
async fn a_save_that_indexes_its_session_reports_progress_before_its_result() {
    let directory = tempfile::tempdir().unwrap();
    let sent = Arc::new(AtomicUsize::new(0));
    let fixture = service::Fixture::start(directory.path(), service(sent.clone()), "").await;
    let server = fixture.mash.clone();
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { server.serve(server_io).await.unwrap() });
    let (read, mut write) = tokio::io::split(client_io);
    let mut read = tokio::io::BufReader::new(read);
    wire_send(&mut write, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"progress-test","version":"1"}}})).await;
    assert_eq!(wire_next(&mut read).await["id"], 1);
    wire_send(
        &mut write,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    let _server = serving.await.unwrap();
    let save = json!({
        "operation_id": "save", "action": "create", "scope": {"kind": "personal"},
        "kind": "note", "state": "active", "review": "established",
        "statement": "Staging resets on Mondays", "recorded_by": "test",
        "evidence": [{"session_id": "live-session", "quote": "note that staging resets on Mondays", "purpose": "endorsement"}]
    });
    wire_send(&mut write, json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"record","arguments":save,"_meta":{"progressToken":"save-one"}}})).await;
    let mut phases = Vec::new();
    let result = loop {
        let message = wire_next(&mut read).await;
        if message.get("id").is_some() {
            break message;
        }
        assert_eq!(message["method"], "notifications/progress");
        assert_eq!(message["params"]["progressToken"], "save-one");
        phases.push(message["params"]["_meta"]["io.getmash/index-progress"]["phase"].clone());
    };
    assert_eq!(result["id"], 2);
    assert_ne!(result["result"]["isError"], true, "{result}");
    assert_eq!(sent.load(Ordering::SeqCst), 2);
    assert!(
        phases.contains(&json!("complete")),
        "the save's own pass reports its end: {phases:?}"
    );
}

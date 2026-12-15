//! The person's correction of a chat's notes: relayed only where the
//! dashboard takes decisions, typed, and refused when the notes changed.
use super::review::dashboard;
use axum::{Json, Router, response::IntoResponse, routing::post};
use serde_json::{Value, json};

fn corrected() -> Value {
    json!({
        "operation_id": "click-1", "revision": "r2", "chat_id": "chat",
        "annotation": {
            "annotator": "chat_facets", "annotator_version": 1, "model": "fixture/model",
            "state": "excluded", "reason": "You marked these notes wrong.", "written_at": 2,
            "facts": [], "source": "person", "revision": "r2"
        }
    })
}

fn routes() -> Router {
    Router::new().route(
        "/v1/annotations/correct",
        post(|Json(input): Json<Value>| async move {
            // Only the typed decision reaches the service, with the machine.
            assert_eq!(input["node_id"], "local");
            assert_eq!(input["correction"], json!({"kind": "wrong"}));
            if input["revision"] != "r1" {
                return (
                    axum::http::StatusCode::CONFLICT,
                    Json(json!({"error":{"kind":"conflict","message":"the notes changed since this page read them; nothing was changed","retryable":false}})),
                )
                    .into_response();
            }
            Json(corrected()).into_response()
        }),
    )
}

fn wrong(revision: &str) -> Value {
    json!({
        "operation_id": "click-1", "id": "chat", "node": "local",
        "revision": revision, "correction": {"kind": "wrong"}
    })
}

#[tokio::test]
async fn dashboard_corrections_are_typed_revision_bound_and_taken_only_where_settings_are() {
    let directory = tempfile::tempdir().unwrap();
    let paths = super::service::serve(directory.path(), routes()).await;
    let private = dashboard(paths.clone(), true, None).await;
    let open = dashboard(paths, false, None).await;
    let client = reqwest::Client::new();
    let send = |address: std::net::SocketAddr, body: Value| {
        let request = client
            .post(format!("http://{address}/api/annotations/correct"))
            .json(&body);
        async move { request.send().await.unwrap() }
    };

    let written = send(private, wrong("r1")).await;
    assert_eq!(written.status(), reqwest::StatusCode::OK);
    assert_eq!(written.json::<Value>().await.unwrap(), corrected());
    let stale = send(private, wrong("r0")).await;
    assert_eq!(stale.status(), reqwest::StatusCode::CONFLICT);
    // Text is never taken, and a dashboard others reach without the
    // services opt-in takes no correction.
    let mut texted = wrong("r1");
    texted["correction"] = json!({"kind": "wrong", "reason": "my own words"});
    assert_eq!(
        send(private, texted).await.status(),
        reqwest::StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(open, wrong("r1")).await.status(),
        reqwest::StatusCode::FORBIDDEN
    );
}

fn background(state: &str) -> Value {
    json!({
        "state": state, "annotator_version": 2, "idle_minutes": 60,
        "sending": [{"node_id": "local", "chat_id": "c", "title": "token sk-live-1234567890abcdef1234", "since": 1}],
        "ready": 3, "active": 1,
        "today": {"input_tokens": 10, "output_tokens": 5, "limit": 1000},
        "exclusions": []
    })
}

fn background_routes() -> Router {
    Router::new()
        .route(
            "/v1/annotations/background",
            post(|| async { Json(background("working")) }),
        )
        .route(
            "/v1/annotations/background/change",
            post(|Json(input): Json<Value>| async move {
                // Only the typed decision reaches the service.
                assert!(input.get("command").is_none());
                let state = if input["action"] == "pause" {
                    "paused"
                } else {
                    "working"
                };
                Json(background(state)).into_response()
            }),
        )
}

#[tokio::test]
async fn dashboard_background_annotation_is_read_anywhere_and_decided_only_where_settings_are() {
    let directory = tempfile::tempdir().unwrap();
    let paths = super::service::serve(directory.path(), background_routes()).await;
    let private = dashboard(paths.clone(), true, None).await;
    let open = dashboard(paths, false, None).await;
    let client = reqwest::Client::new();
    let read: Value = client
        .get(format!("http://{private}/api/annotations/background"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(read["state"], "working");
    assert_eq!(read["ready"], 3);
    let change = |address: std::net::SocketAddr, body: Value| {
        let request = client
            .post(format!(
                "http://{address}/api/annotations/background/change"
            ))
            .json(&body);
        async move { request.send().await.unwrap() }
    };
    let paused = change(private, json!({"action": "pause"})).await;
    assert_eq!(paused.status(), reqwest::StatusCode::OK);
    assert_eq!(paused.json::<Value>().await.unwrap()["state"], "paused");
    // A command or an untyped change is never taken, and a dashboard
    // others reach without the services opt-in decides nothing.
    for refused in [
        json!({"action": "run", "command": "rm -rf /"}),
        json!({"action": "pause", "reason": "mine"}),
        json!({"action": "exclude", "exclusion": {"kind": "folder", "value": "/x"}}),
    ] {
        assert_eq!(
            change(private, refused).await.status(),
            reqwest::StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        change(open, json!({"action": "resume"})).await.status(),
        reqwest::StatusCode::FORBIDDEN
    );
}

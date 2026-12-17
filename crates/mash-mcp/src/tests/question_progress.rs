use super::*;
use mash_app::analytics::{Provenance, Query, ResultSet};
use mash_app::core::questions::progress::{Phase, Snapshot, State};
use std::collections::BTreeMap;
use tokio::sync::Notify;

fn request(id: u32, token: Option<&str>, blocked: bool) -> serde_json::Value {
    let method = if blocked {
        json!({"kind":"sql","sql":"SELECT 7 AS count"})
    } else {
        json!({"kind":"unrecorded","what":"meetings"})
    };
    let mut params = json!({"name":"ask_history","arguments":{
        "question":"What was recorded?", "plan":{
            "interpretation": if blocked {"a count"} else {"unrecorded meetings"},
            "outcome":"answer", "steps":[{"id":"evidence","need":"answer","method":method}]
        }
    }});
    if let Some(token) = token {
        params["_meta"] = json!({"progressToken":token});
    }
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":params})
}

#[tokio::test]
async fn question_progress_is_correlated_concurrent_and_optional() {
    let directory = tempfile::tempdir().unwrap();
    let release = Arc::new(Notify::new());
    let held = Arc::clone(&release);
    let router = axum::Router::new().route(
        "/v1/analytics/query",
        axum::routing::post(move |axum::Json(input): axum::Json<Query>| {
            let held = Arc::clone(&held);
            async move {
                if input.sql == "SELECT 7 AS count" {
                    held.notified().await;
                }
                axum::Json(ResultSet {
                    columns: vec![],
                    rows: vec![],
                    truncated: false,
                    warnings: vec![],
                    provenance: Provenance {
                        source_revision: "fixture".into(),
                        sources: vec![],
                        sql: input.sql,
                        parameters: BTreeMap::new(),
                        executed_at: "2026-01-01T00:00:00Z".into(),
                        scope: None,
                        excluded_undated_messages: 0,
                        coverage: vec![],
                    },
                })
            }
        }),
    );
    let fixture = service::Fixture::start(directory.path(), router, "").await;
    // Neither the mutation gate nor a model permit belongs to this read.
    let _mutation = fixture.mash.gate.lock().await;
    let mash = fixture.mash.clone();
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    let serving = tokio::spawn(async move { mash.serve(server_io).await.unwrap() });
    let (read, mut write) = tokio::io::split(client_io);
    let mut read = tokio::io::BufReader::new(read);
    wire_send(&mut write, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"question-progress-test","version":"1"}}})).await;
    assert_eq!(wire_next(&mut read).await["id"], 1);
    wire_send(
        &mut write,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    let server = serving.await.unwrap();
    wire_send(&mut write, request(2, Some("first"), true)).await;
    let mut sequences = BTreeMap::new();
    loop {
        let value = wire_next(&mut read).await;
        let snapshot = progress(&value, "first", &mut sequences);
        if snapshot
            .steps
            .iter()
            .any(|step| step.state == State::Running)
        {
            break;
        }
    }
    // A second question finishes while the first lookup is still held.
    wire_send(&mut write, request(3, Some("second"), false)).await;
    let mut finished = false;
    loop {
        let value = wire_next(&mut read).await;
        if value.get("id").is_some() {
            assert_eq!(value["id"], 3);
            assert_ne!(value["result"]["isError"], true);
            assert!(finished);
            break;
        }
        let token = value["params"]["progressToken"].as_str().unwrap();
        let snapshot = progress(&value, token, &mut sequences);
        if token == "second" {
            assert!(
                snapshot.interpretation.is_empty()
                    || snapshot.interpretation == "unrecorded meetings"
            );
            finished |= snapshot.phase == Phase::Finished;
        }
    }
    release.notify_one();
    loop {
        let value = wire_next(&mut read).await;
        if value.get("id").is_some() {
            assert_eq!(value["id"], 2);
            assert_ne!(value["result"]["isError"], true);
            break;
        }
        progress(&value, "first", &mut sequences);
    }
    wire_send(&mut write, request(4, None, false)).await;
    let value = wire_next(&mut read).await;
    assert_eq!(value["id"], 4, "no unsolicited progress without a token");
    assert_ne!(value["result"]["isError"], true);
    server.cancel().await.unwrap();
}

fn progress(
    value: &serde_json::Value,
    token: &str,
    sequences: &mut BTreeMap<String, f64>,
) -> Snapshot {
    assert_eq!(value["method"], "notifications/progress");
    let event: rmcp::model::ProgressNotificationParam =
        serde_json::from_value(value["params"].clone()).unwrap();
    assert_eq!(value["params"]["progressToken"], token);
    assert!(event.progress > *sequences.get(token).unwrap_or(&0.0));
    sequences.insert(token.into(), event.progress);
    let meta = event.meta.unwrap();
    assert!(!meta.contains_key("io.getmash/index-progress"));
    serde_json::from_value(meta["io.getmash/question-progress"].clone()).unwrap()
}

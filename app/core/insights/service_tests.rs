//! Service revision checks stay scoped and avoid loading history again.
use super::{Request, Response, current, run};
use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct History {
    revision: u64,
    requests: Vec<(&'static str, Value)>,
}
type SharedHistory = Arc<Mutex<History>>;

async fn source(State(history): State<SharedHistory>, Json(request): Json<Value>) -> Json<Value> {
    let mut history = history.lock().unwrap();
    history.requests.push(("source", request));
    Json(json!({
        "format_version":1, "source_revision":history.revision.to_string(),
        "sources":[], "chats":[], "messages":[], "turns":[], "memories":[], "evidence":[]
    }))
}

async fn revision(State(history): State<SharedHistory>, Json(request): Json<Value>) -> Json<Value> {
    let mut history = history.lock().unwrap();
    history.requests.push(("revision", request));
    Json(json!({"source_revision":history.revision.to_string(), "sources":[]}))
}

#[tokio::test]
async fn analytics_revision_detects_changes_without_reloading_selected_history() {
    let history = SharedHistory::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, format!(
        "version=1\nproviders={{}}\n[server]\napi_url=\"http://{address}\"\ngroup_id=\"personal\"\nnode_id=\"desktop\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n"
    )).unwrap();
    let configuration = crate::config::load(Some(&path)).unwrap();
    let app = Router::new()
        .route("/v1/analytics/source", post(source))
        .route("/v1/analytics/revision", post(revision))
        .with_state(history.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let nodes = Some(vec!["laptop".into()]);
    let Response::Source(before) = run(
        &configuration,
        Request::Source {
            nodes: nodes.clone(),
            selection: Some(crate::analytics::Selection {
                projects: Some(vec!["mash".into()]),
                ..Default::default()
            }),
        },
    )
    .await
    .unwrap() else {
        panic!("expected canonical history")
    };
    current(&configuration, nodes.clone(), &before.source_revision)
        .await
        .unwrap();
    history.lock().unwrap().revision += 1;
    let error = current(&configuration, nodes, &before.source_revision)
        .await
        .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::SourceChanged);
    let history = history.lock().unwrap();
    assert_eq!(history.requests.len(), 3);
    assert_eq!(history.requests[0].0, "source");
    assert_eq!(
        history.requests[0].1["selection"]["projects"],
        json!(["mash"])
    );
    assert_eq!(history.requests[1].0, "revision");
    assert_eq!(history.requests[2].0, "revision");
    for (_, request) in &history.requests {
        assert_eq!(request["nodes"], json!(["laptop"]));
    }
    server.abort();
}

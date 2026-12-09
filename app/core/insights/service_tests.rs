//! Service revision checks stay scoped and avoid loading history again, and a
//! client with no local runtime sends its runtime requests to the service.
use super::{Request, Response, Schema, current, reports, run, runtime, types};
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

/// A node configuration for a service at `address`, with no local runtime.
fn service(
    directory: &std::path::Path,
    address: std::net::SocketAddr,
) -> crate::config::ResolvedConfig {
    let path = directory.join("node.toml");
    std::fs::write(&path, format!(
        "version=1\nproviders={{}}\n[server]\napi_url=\"http://{address}\"\ngroup_id=\"personal\"\nnode_id=\"desktop\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n"
    )).unwrap();
    crate::config::load(Some(&path)).unwrap()
}

#[tokio::test]
async fn analytics_runtime_without_a_local_executable_asks_the_service() {
    type Seen = Arc<Mutex<Vec<(String, String, Value)>>>;
    async fn runtime_route(
        State(seen): State<Seen>,
        headers: axum::http::HeaderMap,
        Json(request): Json<Value>,
    ) -> Json<Value> {
        let header = |name: &str| headers[name].to_str().unwrap().to_owned();
        seen.lock()
            .unwrap()
            .push((header("x-mash-timeout-ms"), header("x-mash-node"), request));
        Json(json!({"ok":true, "result":{"format_version":1, "tables":[]}}))
    }
    let seen = Seen::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let configuration = service(directory.path(), listener.local_addr().unwrap());
    assert_eq!(configuration.analytics.executable, None);
    let app = Router::new()
        .route("/v1/analytics/runtime", post(runtime_route))
        .with_state(seen.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let schema: Schema = runtime::invoke(
        &configuration,
        types::ProcessRequest::ReportInspect {
            request: reports::Action::List,
        },
        1000,
    )
    .await
    .unwrap();
    assert!(schema.tables.is_empty());
    let seen = seen.lock().unwrap();
    // The service gets the request as a local runtime would, and the deadline
    // a local process is given: the request's own and the room to start.
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "31000");
    assert_eq!(seen[0].1, "desktop");
    assert_eq!(
        seen[0].2,
        json!({"operation":"report_inspect", "request":{"action":"list"}})
    );
    server.abort();
}

#[tokio::test]
async fn analytics_service_without_a_runtime_says_how_to_get_one() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let configuration = service(directory.path(), listener.local_addr().unwrap());
    let app = Router::new().route(
        "/v1/analytics/runtime",
        post(|| async { axum::http::StatusCode::SERVICE_UNAVAILABLE }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let error = runtime::invoke::<Schema>(
        &configuration,
        types::ProcessRequest::ReportInspect {
            request: reports::Action::List,
        },
        1000,
    )
    .await
    .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
    assert!(error.error.message.contains("mash insights install"));
    assert_eq!(
        error.error.recommended_action,
        Some(mash_model::Action::InsightsInstall)
    );
    assert!(error.error.message.contains("[analytics].executable"));
    server.abort();
}

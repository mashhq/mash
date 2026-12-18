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
            selection: Some(Box::new(crate::analytics::Selection {
                projects: Some(vec!["mash".into()]),
                ..Default::default()
            })),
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
async fn analytics_explicit_prepare_sends_selectors_then_checks_same_nodes_revision() {
    async fn prepare(
        State(history): State<SharedHistory>,
        Json(request): Json<Value>,
    ) -> Json<Value> {
        let mut history = history.lock().unwrap();
        history.requests.push(("runtime", request));
        Json(json!({"ok":true,"result":{
            "kind":"prepare","source_revision":history.revision.to_string(),
            "unit":"chat","text":"user","coverage":{
                "selected_units":0,"empty_units":0,"eligible_units":0,"sampled_out_units":0,
                "attempted_units":0,"unusable_units":0,"analysed_units":0,"unknown_time_messages":0,
                "selected_messages":0,"text_bytes":0,"sampled":false
            },"sources":[],"units":[]
        }}))
    }
    let history = SharedHistory::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let configuration = service(directory.path(), listener.local_addr().unwrap());
    let app = Router::new()
        .route("/v1/analytics/runtime", post(prepare))
        .route("/v1/analytics/revision", post(revision))
        .with_state(history.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let query = serde_json::from_value(json!({"nodes":["laptop"],"request":{
        "action":"prepare","selection":{"end":"1970-01-01T00:00:00.000999Z"}
    }}))
    .unwrap();
    super::analysis::run(&configuration, directory.path(), query)
        .await
        .unwrap();
    let history = history.lock().unwrap();
    assert_eq!(history.requests.len(), 2);
    assert_eq!(history.requests[0].0, "runtime");
    assert_eq!(history.requests[0].1["operation"], "analysis");
    assert!(history.requests[0].1.get("dataset").is_none());
    assert_eq!(history.requests[0].1["nodes"], json!(["laptop"]));
    assert_eq!(
        history.requests[0].1["request"]["selection"]["end"],
        "1970-01-01T00:00:00.000999Z"
    );
    assert_eq!(
        history.requests[1],
        ("revision", json!({"nodes":["laptop"]}))
    );
    server.abort();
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

#[tokio::test]
async fn analytics_sql_is_not_queued_behind_runtime_work_or_datasets() {
    type Busy = Arc<std::sync::atomic::AtomicUsize>;
    async fn slow_source(State(busy): State<Busy>) -> Json<Value> {
        busy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        Json(json!({}))
    }
    async fn slow_runtime(State(busy): State<Busy>) -> Json<Value> {
        busy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        Json(json!({"ok":false, "error":{"code":"slow", "message":"slow"}}))
    }
    async fn query() -> Json<Value> {
        Json(json!({
            "columns":[{"name":"prompts","type":"INT8"}], "rows":[[3]],
            "truncated":false, "warnings":[],
            "provenance":{"source_revision":"1","sources":[],"sql":"","parameters":{},
                "executed_at":"now","scope":null,"excluded_undated_messages":0}
        }))
    }
    let busy = Busy::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let configuration = Arc::new(service(directory.path(), listener.local_addr().unwrap()));
    let app = Router::new()
        .route("/v1/analytics/runtime", post(slow_runtime))
        .route("/v1/analytics/source", post(slow_source))
        .route("/v1/analytics/query", post(query))
        .with_state(busy.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    // Two runtime requests and two month selections, as a month's
    // reflection reads make, hold every place for runtime work and datasets.
    let mut held: Vec<_> = (0..2)
        .map(|_| {
            let configuration = configuration.clone();
            tokio::spawn(async move {
                run(
                    &configuration,
                    Request::Report {
                        nodes: None,
                        request: reports::Action::List,
                    },
                )
                .await
                .map(|_| ())
            })
        })
        .collect();
    held.extend((0..2).map(|_| {
        let configuration = configuration.clone();
        tokio::spawn(async move { super::source(&configuration, None, None).await.map(|_| ()) })
    }));
    while busy.load(std::sync::atomic::Ordering::SeqCst) < 4 {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let mut sql: super::Query = serde_json::from_str(r#"{"sql":"SELECT 3 AS prompts"}"#).unwrap();
    sql.limits.timeout_ms = 2_000;
    let Response::Query(result) = run(&configuration, Request::Query(Box::new(sql.clone())))
        .await
        .unwrap()
    else {
        panic!("expected a query result")
    };
    assert_eq!(serde_json::to_value(&result.rows).unwrap(), json!([[3]]));
    // A query with a chart is drawn in the runtime, and waits its turn.
    sql.chart =
        Some(serde_json::from_value(json!({"type":"bar","x":"prompts","y":"prompts"})).unwrap());
    let error = run(&configuration, Request::Query(Box::new(sql)))
        .await
        .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::QueryTimeout);
    assert!(error.error.message.contains("within its 2 s time limit"));
    for task in held {
        task.abort();
    }
    server.abort();
}

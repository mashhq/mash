//! A request that runs out of time says which limit stopped it and how to
//! raise it, whether the service, the runtime or this client stopped it.
use super::{Limit, Request, Schema, reports, run, runtime, types};
use axum::{Json, Router, http::StatusCode, routing::post};
use serde_json::{Value, json};
use std::time::Duration;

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

async fn serve(
    app: Router,
) -> (
    crate::config::ResolvedConfig,
    tempfile::TempDir,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let configuration = service(directory.path(), listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (configuration, directory, server)
}

fn query(timeout_ms: u32) -> Request {
    let mut sql: super::Query = serde_json::from_str(r#"{"sql":"SELECT 1"}"#).unwrap();
    sql.limits.timeout_ms = timeout_ms;
    Request::Query(Box::new(sql))
}

fn assert_names_its_limit(error: &crate::AppError, seconds: &str) {
    assert_eq!(error.error.kind, crate::ErrorKind::QueryTimeout);
    assert_eq!(error.code, 12);
    assert!(!error.error.retryable);
    assert!(
        error
            .error
            .message
            .contains(&format!("within its {seconds} s time limit"))
            && error.error.message.contains("up to 120 s"),
        "{}",
        error.error.message
    );
}

/// Mash Beads mash-bsnu: a service that never answers was reported as a
/// usage error, "analysis exceeded its execution deadline".
#[tokio::test]
async fn a_query_the_service_never_answers_names_its_time_limit() {
    let app = Router::new().route(
        "/v1/analytics/query",
        post(|| async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            StatusCode::OK
        }),
    );
    let (configuration, _directory, server) = serve(app).await;
    let error = run(&configuration, query(1_000)).await.unwrap_err();
    assert_names_its_limit(&error, "1");
    server.abort();
}

/// The service stops a query at the same limit and says so; its answer,
/// arriving just after the limit, is the one reported.
#[tokio::test]
async fn the_services_own_time_limit_answer_is_kept() {
    let app = Router::new().route(
        "/v1/analytics/query",
        post(|| async {
            tokio::time::sleep(Duration::from_millis(1_300)).await;
            let mut stopped = crate::AppError::query_timeout(Duration::from_secs(1));
            stopped.error.message.push_str(" (from the service)");
            (StatusCode::BAD_REQUEST, Json(stopped))
        }),
    );
    let (configuration, _directory, server) = serve(app).await;
    let error = run(&configuration, query(1_000)).await.unwrap_err();
    assert_names_its_limit(&error, "1");
    assert!(error.error.message.ends_with("(from the service)"));
    server.abort();
}

#[tokio::test]
async fn the_runtimes_deadline_names_the_requests_time_limit() {
    let app = Router::new().route(
        "/v1/analytics/runtime",
        post(|| async {
            Json::<Value>(json!({"ok":false, "error":{"code":"deadline",
                "message":"Analysis exceeded its execution deadline."}}))
        }),
    );
    let (configuration, _directory, server) = serve(app).await;
    let error = runtime::invoke::<Schema>(
        &configuration,
        types::ProcessRequest::ReportInspect {
            request: reports::Action::List,
        },
        1_500,
    )
    .await
    .unwrap_err();
    assert_names_its_limit(&error, "1.5");
    server.abort();
}

#[test]
fn a_fixed_limit_says_it_cannot_be_raised() {
    let error = Limit::of(&Request::Status).exceeded();
    assert_eq!(error.error.kind, crate::ErrorKind::QueryTimeout);
    assert!(error.error.message.contains("within its 30 s time limit"));
    assert!(error.error.message.contains("fixed"));
    assert!(!error.error.message.contains("120 s"));
    let chosen = Limit::of(&query(4_000));
    assert_eq!(chosen.wait(), Duration::from_secs(7));
}

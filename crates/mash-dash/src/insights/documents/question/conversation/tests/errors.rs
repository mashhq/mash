use super::*;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy)]
enum Failure {
    Uncited,
    TooManyCalls,
    DuplicateIds,
    Provider,
}

#[derive(Clone)]
struct Fault {
    failure: Failure,
    requests: Arc<AtomicUsize>,
    lookups: Arc<AtomicUsize>,
}

async fn completion(State(state): State<Fault>) -> Response {
    state.requests.fetch_add(1, Ordering::SeqCst);
    if matches!(state.failure, Failure::Provider) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error":{"message":"Synthetic provider refusal"}})),
        )
            .into_response();
    }
    let message = if matches!(state.failure, Failure::Uncited) {
        json!({"role":"assistant","content":json!({"state":"answered","parts":[{"text":"An unsupported claim","citations":[]}],"limitations":[]}).to_string()})
    } else {
        let count = if matches!(state.failure, Failure::TooManyCalls) {
            13
        } else {
            1
        };
        let calls: Vec<_> = (0..count).map(|index| json!({
            "id": if matches!(state.failure, Failure::DuplicateIds) { "same".into() } else { format!("call-{index}") },
            "type":"function", "function":{"name":"lookup","arguments":json!({"kind":"query","sql":"SELECT 1","parameters":{}}).to_string()}
        })).collect();
        json!({"role":"assistant","tool_calls":calls})
    };
    let finish = if matches!(state.failure, Failure::Uncited) {
        "stop"
    } else {
        "tool_calls"
    };
    Json(json!({"choices":[{"message":message,"finish_reason":finish}],"usage":{"prompt_tokens":10,"completion_tokens":10}})).into_response()
}

async fn lookup(State(state): State<Fault>) -> StatusCode {
    state.lookups.fetch_add(1, Ordering::SeqCst);
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn refused(failure: Failure, requests: usize, lookups: usize, message: &str) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Fault {
        failure,
        requests: Arc::default(),
        lookups: Arc::default(),
    };
    let app = Router::new()
        .route("/chat/completions", post(completion))
        .route(
            "/v1/analytics/schema",
            get(|| async { Json(mash_app::analytics::schema()) }),
        )
        .route("/v1/analytics/query", post(lookup))
        .with_state(state.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, format!("version=1\nproviders={{}}\n[server]\napi_url='http://{address}'\ngroup_id='fixture'\nnode_id='desktop'\ntoken_env='MASH_TEST_API_TOKEN'\n")).unwrap();
    let configuration = mash_app::config::load(Some(&path)).unwrap();
    let assistant = serde_json::from_value::<Assistant>(json!({
        "base_url":format!("http://{address}"),"token_env":"UNUSED","model":"fixture/model"
    }))
    .unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        answer(
            Scope {
                configuration: &configuration,
                nodes: None,
                selection: QueryScope::default(),
                time_zone: "UTC".into(),
            },
            &assistant,
            "fake-fixture-token",
            "A synthetic question".into(),
            Progress::default(),
        ),
    )
    .await
    .unwrap();
    server.abort();
    let error = result.unwrap_err();
    assert!(
        error.error.message.contains(message),
        "{}",
        error.error.message
    );
    assert_eq!(state.requests.load(Ordering::SeqCst), requests);
    assert_eq!(state.lookups.load(Ordering::SeqCst), lookups);
}

#[tokio::test]
async fn invalid_answer_gets_only_one_correction() {
    refused(Failure::Uncited, 2, 0, "citations").await;
}

#[tokio::test]
async fn excess_calls_and_repeated_call_ids_do_not_execute() {
    refused(Failure::TooManyCalls, 1, 0, "lookup limit").await;
    // The first call fails at the service. Reusing its ID in the next model
    // reply is refused before a second lookup can execute.
    refused(Failure::DuplicateIds, 2, 1, "repeated lookup ID").await;
}

#[tokio::test]
async fn provider_failure_is_not_retried() {
    refused(Failure::Provider, 1, 0, "not retried").await;
}

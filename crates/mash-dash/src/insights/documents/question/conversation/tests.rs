use super::*;
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use mash_app::analytics::{Column, Provenance, Query, QueryScope, ResultSet, Scalar};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

mod errors;

#[derive(Clone)]
struct Fixture {
    requests: Arc<Mutex<Vec<Value>>>,
    queries: Arc<Mutex<Vec<Query>>>,
    barrier: Arc<tokio::sync::Barrier>,
}

async fn completion(State(state): State<Fixture>, Json(request): Json<Value>) -> Json<Value> {
    let mut requests = state.requests.lock().unwrap();
    requests.push(request);
    let message = if requests.len() == 1 {
        json!({"role":"assistant","tool_calls":[
            {"id":"first","type":"function","function":{"name":"lookup","arguments":json!({"kind":"query","sql":"SELECT 1 AS count","parameters":{}}).to_string()}},
            {"id":"second","type":"function","function":{"name":"lookup","arguments":json!({"kind":"query","sql":"SELECT 2 AS count","parameters":{}}).to_string()}}
        ]})
    } else {
        json!({"role":"assistant","content":json!({"state":"answered","parts":[{"text":"The two scoped counts are 1 and 2.","citations":["r1","r2"]}],"limitations":[]}).to_string()})
    };
    Json(
        json!({"choices":[{"message":message,"finish_reason":if requests.len()==1 {"tool_calls"} else {"stop"}}],"usage":{"prompt_tokens":10,"completion_tokens":20}}),
    )
}

async fn query(State(state): State<Fixture>, Json(query): Json<Query>) -> Json<ResultSet> {
    state.queries.lock().unwrap().push(query.clone());
    // Both independent requests must arrive before either one can finish.
    state.barrier.wait().await;
    Json(ResultSet {
        columns: vec![Column {
            name: "count".into(),
            kind: "integer".into(),
        }],
        rows: vec![vec![Scalar::Integer(if query.sql.contains('1') {
            1
        } else {
            2
        })]],
        truncated: false,
        warnings: vec![],
        provenance: Provenance {
            source_revision: "fixture-revision".into(),
            sources: vec![],
            sql: query.sql,
            parameters: query.parameters,
            executed_at: "2026-12-17T10:00:00Z".into(),
            scope: query.selection,
            excluded_undated_messages: 0,
            coverage: vec![],
        },
    })
}

#[tokio::test]
async fn one_conversation_batches_independent_tools_and_answers_from_their_results() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let state = Fixture {
        requests: Arc::default(),
        queries: Arc::default(),
        barrier: Arc::new(tokio::sync::Barrier::new(2)),
    };
    let app = Router::new()
        .route("/chat/completions", post(completion))
        .route(
            "/v1/analytics/schema",
            get(|| async { Json(mash_app::analytics::schema()) }),
        )
        .route("/v1/analytics/query", post(query))
        .with_state(state.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, format!("version=1\nproviders={{}}\n[server]\napi_url='http://{address}'\ngroup_id='fixture'\nnode_id='desktop'\ntoken_env='MASH_TEST_API_TOKEN'\n")).unwrap();
    let configuration = mash_app::config::load(Some(&path)).unwrap();
    let assistant = serde_json::from_value::<Assistant>(json!({
        "base_url":format!("http://{address}"),"token_env":"UNUSED","model":"fixture/same-model","reflection_model":"fixture/unused-model"
    })).unwrap();
    let selection = QueryScope {
        start: Some(1_000),
        end: Some(2_000),
        projects: Some(vec!["fixture-project".into()]),
        ..QueryScope::default()
    };
    let answer = tokio::time::timeout(
        Duration::from_secs(10),
        answer(
            Scope {
                configuration: &configuration,
                nodes: Some(vec!["desktop".into()]),
                selection: selection.clone(),
                time_zone: "UTC".into(),
            },
            &assistant,
            "fake-fixture-token",
            "Compare the two counts.".into(),
            Progress::default(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    server.abort();
    assert_eq!(answer.spend.requests, 2);
    assert_eq!(answer.spend.input_tokens, Some(20));
    assert_eq!(answer.spend.output_tokens, Some(40));
    assert_eq!(answer.spend.cost_usd, None, "unreported cost stays unknown");
    assert_eq!(answer.parts[0].citations.len(), 2);
    assert_eq!(answer.lookups.len(), 2);
    let requests = state.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(
        requests
            .iter()
            .all(|request| request["model"] == "fixture/same-model")
    );
    let messages = requests[1]["messages"].as_array().unwrap();
    assert_eq!(
        messages
            .iter()
            .filter(|message| message["role"] == "tool")
            .count(),
        2
    );
    assert!(messages.iter().any(|message| {
        message["role"] == "assistant"
            && message["tool_calls"]
                .as_array()
                .is_some_and(|calls| calls.len() == 2)
    }));
    assert!(
        state
            .queries
            .lock()
            .unwrap()
            .iter()
            .all(|query| query.selection.as_ref() == Some(&selection)
                && query.nodes == Some(vec!["desktop".into()]))
    );
}

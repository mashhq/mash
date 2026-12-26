use super::{Page, ReadRequest, documents, prepare, read};
use crate::Dash;
use axum::{
    Json, Router,
    extract::{OriginalUri, State},
    routing::post,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Requests = Arc<Mutex<Vec<(String, Value)>>>;

struct Fixture {
    dash: Arc<Dash>,
    requests: Requests,
    _directory: tempfile::TempDir,
}

async fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let requests = Requests::default();
    let service = Router::new()
        .route("/v1/analytics/source", post(server))
        .route("/v1/analytics/query", post(server))
        .route("/v1/analytics/runtime", post(server))
        .route("/v1/assistant/openai/chat/completions", post(server))
        .with_state(requests.clone());
    let paths = crate::tests::service::serve(directory.path(), service).await;
    let dash = Arc::new(Dash {
        console: std::sync::Arc::new(crate::console::StubConsole::new()),
        paths,
        hosts: crate::allowed_hosts("127.0.0.1:0".parse().unwrap()),
        loopback: true,
        access: crate::access::Access::new(None),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
        services: crate::services::Services::load(None).unwrap(),
        live: crate::live::Live::new(None),
        questions: Arc::new(tokio::sync::Semaphore::new(2)),
    });
    Fixture {
        dash,
        requests,
        _directory: directory,
    }
}

async fn server(
    State(requests): State<Requests>,
    OriginalUri(uri): OriginalUri,
    headers: axum::http::HeaderMap,
    Json(request): Json<Value>,
) -> Json<Value> {
    assert_eq!(
        headers["authorization"],
        crate::tests::service::credential()
    );
    requests
        .lock()
        .unwrap()
        .push((uri.path().into(), request.clone()));
    let answer = match uri.path() {
        "/v1/analytics/source" => json!({
            "format_version": 1, "source_revision":"snapshot", "sources":[], "chats":[],
            "messages":[], "turns":[], "memories":[], "evidence":[]
        }),
        "/v1/analytics/query" => json!({
            "columns":[], "rows":[], "truncated":false, "warnings":[], "provenance":{
                "source_revision":"snapshot","sources":[],"sql":"","parameters":{},"executed_at":"now",
                "scope":null,"excluded_undated_messages":0
            }
        }),
        _ if request["operation"] == "document" => {
            let mut prepared = page().prepared;
            prepared.preset = serde_json::from_value(request["request"]["preset"].clone()).ok();
            json!({"ok":true,"result":{"reports":[],"prepared":prepared}})
        }
        _ if request["operation"] == "document_read" => json!({"ok":true, "result":page().data}),
        _ => panic!("read-only reports must not call a model"),
    };
    Json(answer)
}

fn page() -> Page {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../app/core/insights/reflection_fixture.json"
    ))
    .unwrap();
    let context = fixture["result"]["context"].clone();
    Page {
        prepared:serde_json::from_value(json!({"scope_key":"scope", "period":context["period"], "report":{
            "format_version":1,"id":"a".repeat(32),"revision":1,"created_at":"now","updated_at":"now",
            "definition":{"name":"Report","time_zone":"America/New_York", "scope":{"projects":["mash"],"nodes":["daikon"]},"sections":[]}
        }})).unwrap(),
        data:serde_json::from_value(json!({"context":context,"memory_fingerprint":null,"sections":[]})).unwrap(),
    }
}

#[tokio::test]
async fn monthly_report_read_reaches_runtime_through_the_authenticated_http_router() {
    let mut fixture = fixture().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let state = std::sync::Arc::get_mut(&mut fixture.dash).unwrap();
    state.hosts = crate::allowed_hosts(address);
    state.loopback = false;
    state.access = crate::access::Access::new(Some(token));
    assert!(!state.services.managed());
    let router = crate::router(fixture.dash.clone());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let response = reqwest::Client::new()
        .post(format!("http://{address}/api/insights/documents/month"))
        .bearer_auth(token)
        .header("Origin", format!("http://{address}"))
        .json(&serde_json::json!({"month":"2026-11-01","time_zone":"America/New_York"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let result: serde_json::Value = response.json().await.unwrap();
    assert_eq!(result["prepared"]["scope_key"], "scope");
    assert_eq!(result["prepared"]["preset"]["month"], "2026-11-01");
    assert_eq!(
        result["data"]["context"]["source_revision"],
        page().data.context.source_revision
    );
    assert!(
        !fixture
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|(path, _)| path == "/chat/completions")
    );
    task.abort();
}

#[tokio::test]
async fn monthly_preset_uses_common_read_without_writes_and_binds_followup_identity() {
    let fixture = fixture().await;
    let expected = page().prepared;
    let request = || ReadRequest {
        id: expected.report.id.clone(),
        expected_revision: expected.report.revision,
        preset: Some(documents::MonthPreset {
            month: "2026-11-01".into(),
            time_zone: "America/New_York".into(),
        }),
    };
    let result = read(&fixture.dash, request()).await.unwrap();
    assert_eq!(result.prepared.report.id, expected.report.id);
    assert_eq!(result.prepared.preset.unwrap().month, "2026-11-01");
    let mut wrong_id = request();
    wrong_id.id = "another-report".into();
    assert!(prepare(&fixture.dash, wrong_id).await.is_err());
    let mut wrong_revision = request();
    wrong_revision.expected_revision += 1;
    assert!(prepare(&fixture.dash, wrong_revision).await.is_err());
    let requests = fixture.requests.lock().unwrap();
    let definitions: Vec<_> = requests
        .iter()
        .filter(|(_, body)| body["operation"] == "document")
        .collect();
    assert_eq!(definitions.len(), 3);
    for (_, body) in definitions {
        assert_eq!(body["request"]["action"], "month");
        assert_eq!(body["request"]["preset"]["month"], "2026-11-01");
        assert_eq!(body["request"]["preset"]["time_zone"], "America/New_York");
    }
    assert_eq!(
        requests
            .iter()
            .filter(|(_, body)| body["operation"] == "document_read")
            .count(),
        1
    );
    assert!(!requests.iter().any(|(path, _)| path == "/chat/completions"));
}

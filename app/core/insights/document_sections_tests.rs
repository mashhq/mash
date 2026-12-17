//! Report scope survives every service boundary, including memory and writing.
use super::{Request, Response, document_lookups, document_sections, documents, run};
use axum::{
    Json, Router,
    extract::{OriginalUri, State},
    routing::post,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

type Seen = Arc<Mutex<Vec<(String, Value)>>>;

#[test]
fn all_history_questions_remove_only_dates_and_leave_report_scope_bounded() {
    let mut page = prepared();
    page.report.definition.scope.topics = Some(vec!["a".repeat(16)]);
    page.report.definition.scope.subjects = Some(vec!["b".repeat(16)]);
    let scope = &page.report.definition.scope;
    let bounded = scope.query_scope(&page.period).unwrap();
    let all = scope
        .question_scope(&page.period, documents::QuestionPeriod::AllHistory)
        .unwrap();
    let mut expected = bounded.clone();
    expected.start = None;
    expected.end = None;
    assert_eq!(all, expected);
    assert_eq!(scope.query_scope(&page.period).unwrap(), bounded);
    assert_eq!(
        scope
            .question_scope(&page.period, documents::QuestionPeriod::Report)
            .unwrap(),
        bounded
    );
    let legacy: documents::ReportSection = serde_json::from_value(json!({
        "type":"question", "id":"ever", "question":"Did we ever discuss storage?"
    }))
    .unwrap();
    assert!(matches!(
        legacy,
        documents::ReportSection::Question {
            period: documents::QuestionPeriod::Report,
            ..
        }
    ));
    assert!(
        serde_json::to_value(legacy)
            .unwrap()
            .get("period")
            .is_none()
    );
}

async fn answer(
    State(seen): State<Seen>,
    OriginalUri(uri): OriginalUri,
    Json(request): Json<Value>,
) -> Json<Value> {
    seen.lock()
        .unwrap()
        .push((uri.path().into(), request.clone()));
    match uri.path() {
        "/v1/analytics/source" => Json(json!({
            "format_version":1, "source_revision":"snapshot", "sources":[],
            "chats":[], "messages":[], "turns":[], "memories":[], "evidence":[]
        })),
        "/v1/analytics/query" => Json(json!({
            "columns":[], "rows":[], "truncated":false, "warnings":[],
            "provenance":{"source_revision":"snapshot", "sources":[], "sql":"", "parameters":{}, "executed_at":"now", "scope":null, "excluded_undated_messages":0}
        })),
        _ if request["operation"] == "document" => {
            assert_eq!(request["question_periods"], true);
            Json(json!({"ok":true, "result":{"reports":[], "prepared":null}}))
        }
        _ if request["operation"] == "document_read" => {
            let fixture: Value =
                serde_json::from_str(include_str!("reflection_fixture.json")).unwrap();
            let mut context = fixture["result"]["context"].clone();
            context["source_revision"] = json!("snapshot");
            Json(json!({"ok":true, "result":{
                "context":context, "memory_fingerprint":null, "sections":[]
            }}))
        }
        _ if request["operation"] == "document_lookup" => {
            Json(json!({"ok":true, "result":{"messages":[], "more":false}}))
        }
        _ => Json(json!({"ok":true, "result":{
            "state":"current", "saved":{
                "format_version":1, "scope_key":"scope", "content":request["draft"],
                "history_fingerprint":"history", "chats":[], "records":[], "memory_fingerprint":null,
                "provenance":{"period":request["period"], "source_revision":"snapshot",
                    "generated_by":{"via":"mashy", "model":"fixture/model"}, "generated_at":"2026-12-01T00:00:00Z"}
            }
        }})),
    }
}

pub(super) fn prepared() -> documents::PreparedDocument {
    serde_json::from_value(json!({
        "scope_key":"scope",
        "period":{"start":"2026-11-01T00:00:00-04:00", "end":"2026-12-01T00:00:00-05:00", "time_zone":"America/New_York"},
        "report":{"format_version":1, "id":"a".repeat(32), "revision":1,
            "created_at":"now", "updated_at":"now", "definition":{
                "name":"Hermes", "time_zone":"America/New_York",
                "scope":{"nodes":["daikon"], "projects":["mash"], "agents":["codex"], "exporters":["hermes-engineer"], "sources":["source-a"]},
                "sections":[{"type":"builtin", "id":"summary", "kind":"summary"}]
            }}
    })).unwrap()
}

#[tokio::test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end fixture verifies all report service boundaries"
)]
async fn report_read_and_write_keep_scope_and_expected_evidence() {
    let seen = Seen::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, format!(
        "version=1\nproviders={{}}\n[server]\napi_url=\"http://{address}\"\ngroup_id=\"personal\"\nnode_id=\"desktop\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n"
    )).unwrap();
    let configuration = crate::config::load(Some(&path)).unwrap();
    let app = Router::new()
        .route("/v1/analytics/source", post(answer))
        .route("/v1/analytics/query", post(answer))
        .route("/v1/analytics/runtime", post(answer))
        .with_state(seen.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let listed = run(&configuration, Request::Document(documents::Action::List))
        .await
        .unwrap();
    assert!(matches!(listed, Response::Document(_)));
    let page = run(&configuration, Request::DocumentRead(Box::new(prepared())))
        .await
        .unwrap();
    assert!(matches!(page, Response::DocumentRead(_)));
    let written = run(
        &configuration,
        Request::DocumentSection(Box::new(document_sections::Write {
            prepared: prepared(),
            draft: document_sections::Draft::Summary {
                headline: "Hello".into(),
                summary: "World".into(),
            },
            model: "fixture/model".into(),
            expected_history_fingerprint: "history".into(),
            expected_source_revision: "snapshot".into(),
            expected_memory_fingerprint: None,
        })),
    )
    .await
    .unwrap();
    assert!(matches!(written, Response::DocumentSection(_)));
    let found = run(
        &configuration,
        Request::DocumentLookup(Box::new(document_lookups::Request {
            prepared: prepared(),
            lookup: document_lookups::Lookup::Search {
                query: "needle".into(),
                by: None,
            },
            expected_history_fingerprint: "history".into(),
            expected_source_revision: "snapshot".into(),
        })),
    )
    .await
    .unwrap();
    assert!(matches!(found, Response::DocumentLookup(_)));
    server.abort();
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen.iter()
            .filter(|(path, _)| path.ends_with("/query"))
            .count(),
        8
    );
    for (path, request) in seen.iter().filter(|(path, _)| !path.ends_with("/runtime")) {
        assert_eq!(request["nodes"], json!(["daikon"]), "{path}");
        for (field, value) in [
            ("projects", "mash"),
            ("agents", "codex"),
            ("exporters", "hermes-engineer"),
            ("sources", "source-a"),
        ] {
            assert_eq!(
                request["selection"][field],
                json!([value]),
                "{path}: {field}"
            );
        }
        let memory = [
            crate::analytics::REFLECTION_MEMORY,
            crate::analytics::REFLECTION_MEMORY_LINKS,
            crate::analytics::REFLECTION_MEMORY_READS,
        ]
        .iter()
        .any(|sql| request["sql"] == *sql);
        if memory {
            assert!(request["selection"]["start"].is_null());
            assert!(request["selection"]["end"].is_null());
            assert_eq!(request["parameters"]["from"], "2026-11-01T00:00:00-04:00");
            assert_eq!(request["parameters"]["to"], "2026-12-01T00:00:00-05:00");
        } else {
            assert_eq!(request["selection"]["start"], 1_793_505_600_000_i64);
            assert_eq!(request["selection"]["end"], 1_796_101_200_000_i64);
        }
    }
    let (_, write) = seen
        .iter()
        .find(|(_, request)| request["operation"] == "document_section")
        .unwrap();
    assert_eq!(write["expected_history_fingerprint"], "history");
    assert_eq!(write["expected_source_revision"], "snapshot");
    assert_eq!(write["definition"]["scope"]["nodes"], json!(["daikon"]));
    assert_eq!(write["dataset"]["source_revision"], "snapshot");
    let (_, lookup) = seen
        .iter()
        .find(|(_, request)| request["operation"] == "document_lookup")
        .unwrap();
    assert_eq!(lookup["expected_history_fingerprint"], "history");
    assert_eq!(lookup["expected_source_revision"], "snapshot");
    assert_eq!(lookup["lookup"]["query"], "needle");
}

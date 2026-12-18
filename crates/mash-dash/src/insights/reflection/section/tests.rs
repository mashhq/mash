//! No paid requests: a fake model and service exercise the writer's protocol.
use super::write;
use crate::{Dash, insights::documents::Page};
use axum::{
    Json, Router,
    extract::{OriginalUri, State},
    http::StatusCode,
    routing::post,
};
use mash_app::core::insights::documents::ReportSectionKind;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
#[path = "scoring_tests.rs"]
mod scoring_tests;

#[derive(Clone, Copy)]
pub(in crate::insights) enum Mode {
    Writes,
    Corrects,
    NeedsFreshConversation,
    Rejects,
    Changed,
    Looks,
    Fails,
    UnsupportedSchema,
    CutOff,
    TruncatedSummary,
    StillTruncatedSummary,
    CompleteAtLimit,
    /// The first draft calls the person "she"; the correction does not.
    Gendered,
}

#[derive(Clone)]
pub(in crate::insights) struct Server {
    mode: Mode,
    pub(in crate::insights) requests: Arc<Mutex<Vec<(String, Value)>>>,
    pub(in crate::insights) read:
        Arc<Mutex<Option<mash_app::core::insights::document_sections::Page>>>,
}

async fn answer(
    State(server): State<Server>,
    OriginalUri(uri): OriginalUri,
    headers: axum::http::HeaderMap,
    Json(request): Json<Value>,
) -> (StatusCode, Json<Value>) {
    // The dashboard sends the service its machine credential, never a model key.
    if uri.path().starts_with("/v1/") {
        assert_eq!(
            headers["authorization"],
            crate::tests::service::credential()
        );
    }
    // The model service's routes, as the Mash service's gateway passes them on.
    let path = uri
        .path()
        .strip_prefix("/v1/assistant/openai")
        .unwrap_or(uri.path());
    let mut requests = server.requests.lock().unwrap();
    requests.push((path.into(), request.clone()));
    let number = requests
        .iter()
        .filter(|(path, _)| path == "/chat/completions")
        .count();
    if let Some(answer) = scoring_tests::answer(&server, path, &request) {
        return answer;
    }
    let result = match path {
        "/chat/completions" => {
            if matches!(server.mode, Mode::UnsupportedSchema) {
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({})));
            }
            if matches!(server.mode, Mode::CutOff) {
                return (
                    StatusCode::OK,
                    Json(
                        json!({"choices":[{"message":{"content":"partial draft"},"finish_reason":"length"}]}),
                    ),
                );
            }
            if matches!(server.mode, Mode::Fails) {
                return (StatusCode::PAYMENT_REQUIRED, Json(json!({})));
            }
            if matches!(server.mode, Mode::Looks) && number == 1 {
                json!({"choices":[{"message":{"tool_calls":[{"id":"lookup-1","function":{
                    "name":"lookup", "arguments":json!({"lookup":{"kind":"search","query":"needle","by":"reader"}}).to_string()
                }}]},"finish_reason":"tool_calls"}]})
            } else {
                let text = if matches!(server.mode, Mode::CompleteAtLimit) {
                    json!({"kind":"summary","headline":"Your work","summary":format!("{}.", "x".repeat(399))}).to_string()
                } else if matches!(server.mode, Mode::StillTruncatedSummary)
                    || (matches!(server.mode, Mode::TruncatedSummary) && number == 1)
                {
                    json!({"kind":"summary","headline":"Your work","summary":"x".repeat(400)})
                        .to_string()
                } else if matches!(server.mode, Mode::Corrects) && number == 1 {
                    "not JSON".into()
                } else if matches!(server.mode, Mode::NeedsFreshConversation) && number != 3 {
                    "not a draft".into()
                } else if matches!(server.mode, Mode::Gendered) && number == 1 {
                    json!({"kind":"summary","headline":"Your work","summary":"She focused on the export."})
                        .to_string()
                } else {
                    json!({"kind":"summary","headline":"Your work","summary":"You focused."})
                        .to_string()
                };
                json!({"choices":[{"message":{"content":text},"finish_reason":"stop"}]})
            }
        }
        "/v1/analytics/source" => {
            json!({"format_version":1,"source_revision":"snapshot", "sources":[],"chats":[],"messages":[],"turns":[],"memories":[],"evidence":[]})
        }
        "/v1/analytics/query" => {
            json!({"columns":[],"rows":[],"truncated":false,"warnings":[],"provenance":{
                "source_revision":"snapshot","sources":[],"sql":"","parameters":{},"executed_at":"now","scope":null,"excluded_undated_messages":0
            }})
        }
        _ if request["operation"] == "document" => {
            let mut prepared = page().prepared;
            prepared.preset = serde_json::from_value(request["request"]["preset"].clone()).ok();
            json!({"ok":true,"result":{"reports":[],"prepared":prepared}})
        }
        _ if request["operation"] == "document_read" => {
            json!({"ok":true,"result":server.read.lock().unwrap().clone().unwrap_or_else(|| page().data)})
        }
        _ if request["operation"] == "document_lookup" => {
            json!({"ok":true,"result":{"messages":[],"more":false}})
        }
        _ if matches!(server.mode, Mode::Rejects | Mode::Changed) => json!({"ok":false,"error":{
            "code":if matches!(server.mode, Mode::Changed) {"report_evidence_changed"} else {"invalid_writeup"}, "message":"fixture rejection"
        }}),
        _ => json!({"ok":true,"result":{"state":"current","saved":{
            "format_version":1,"scope_key":"scope","content":request["draft"],"history_fingerprint":"history","chats":[],"records":[],"memory_fingerprint":null,
            "provenance":{"period":request["period"],"source_revision":"snapshot","generated_by":{"via":"mashy","model":"fixture/model"},"generated_at":"now"}
        }}}),
    };
    (StatusCode::OK, Json(result))
}

#[tokio::test]
async fn explicit_section_stops_after_the_correction() {
    let fixture = fixture(Mode::NeedsFreshConversation).await;
    assert!(
        write(&fixture.dash, &page(), ReportSectionKind::Summary)
            .await
            .is_err()
    );
    let requests = fixture.server.requests.lock().unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|(path, _)| path == "/chat/completions")
            .count(),
        2
    );
    assert!(
        !requests
            .iter()
            .any(|(_, request)| request["operation"] == "document_section")
    );
}

pub(in crate::insights) struct Fixture {
    pub(in crate::insights) dash: Arc<Dash>,
    pub(in crate::insights) server: Server,
    task: tokio::task::JoinHandle<()>,
    _directory: tempfile::TempDir,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(in crate::insights) async fn fixture(mode: Mode) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server {
        mode,
        requests: Arc::default(),
        read: Arc::default(),
    };
    let app = Router::new()
        .route("/decide", post(answer))
        .route("/v1/analytics/revision", post(answer))
        .route("/v1/assistant/openai/chat/completions", post(answer))
        .route(
            "/v1/assistant",
            axum::routing::get(|| async {
                Json(crate::tests::service::offered(
                    "fixture/model",
                    None,
                    100_000,
                    None,
                ))
            }),
        )
        .route("/v1/analytics/source", post(answer))
        .route("/v1/analytics/query", post(answer))
        .route("/v1/analytics/runtime", post(answer))
        .with_state(server.clone());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let config = directory.path().join("node.toml");
    std::fs::write(&config, format!("version=1\nproviders={{}}\n[server]\napi_url='http://{address}'\ngroup_id='fixture'\nnode_id='home'\ntoken_env='HOME'\n")).unwrap();
    let paths = mash_app::core::Paths {
        config: Some(config),
        models_dir: None,
    };
    let dash = Dash {
        console: crate::mcp::console::Console::new(paths.clone()),
        paths,
        hosts: crate::allowed_hosts(address),
        loopback: true,
        access: crate::access::Access::new(None),
        model_work: Arc::new(tokio::sync::Semaphore::new(0)),
        services: crate::services::Services::load(None).unwrap(),
        live: crate::live::Live::new(None),
        questions: Arc::new(tokio::sync::Semaphore::new(2)),
        reflections: crate::insights::Writings::default(),
    };
    Fixture {
        dash: Arc::new(dash),
        server,
        task,
        _directory: directory,
    }
}

pub(in crate::insights) fn page() -> Page {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../../app/core/insights/reflection_fixture.json"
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
async fn section_writer_corrects_once_and_never_retries_service_or_evidence_failures() {
    for (mode, succeeds, expected_calls, expected_saves) in [
        (Mode::Writes, true, 1, 1),
        (Mode::Corrects, true, 2, 1),
        (Mode::TruncatedSummary, true, 2, 1),
        (Mode::StillTruncatedSummary, false, 2, 0),
        (Mode::CompleteAtLimit, true, 1, 1),
        (Mode::Gendered, true, 2, 1),
        (Mode::Rejects, false, 2, 2),
        (Mode::Changed, false, 1, 1),
        (Mode::Fails, false, 1, 0),
        (Mode::UnsupportedSchema, false, 1, 0),
        (Mode::CutOff, false, 1, 0),
    ] {
        let fixture = fixture(mode).await;
        assert_eq!(
            write(&fixture.dash, &page(), ReportSectionKind::Summary)
                .await
                .is_ok(),
            succeeds
        );
        let requests = fixture.server.requests.lock().unwrap();
        let calls: Vec<_> = requests
            .iter()
            .filter(|(path, _)| path == "/chat/completions")
            .collect();
        assert_eq!(calls.len(), expected_calls);
        assert_eq!(
            requests
                .iter()
                .filter(|(_, r)| r["operation"] == "document_section")
                .count(),
            expected_saves
        );
        assert!(
            calls
                .iter()
                .map(|(_, r)| r["max_tokens"].as_u64().unwrap())
                .sum::<u64>()
                <= 100_000
        );
        for (_, request) in calls {
            assert_eq!(request["response_format"]["json_schema"]["strict"], true);
            // The rule as it reads inside the request's JSON.
            let rule = Value::from(mash_app::shared::protocol::wording::RULE).to_string();
            assert!(
                request["messages"][0]
                    .to_string()
                    .contains(rule.trim_matches('"'))
            );
            assert_eq!(request["tools"].as_array().unwrap().len(), 1);
            assert!(request.get("provider").is_none());
            assert_eq!(
                request["response_format"]["json_schema"]["schema"]["properties"]["kind"]["enum"],
                json!(["summary"])
            );
        }
    }
}

#[tokio::test]
async fn configured_allowance_is_used_for_an_explicit_section_but_month_budget_remains_bounded() {
    let explicit = fixture(Mode::Writes).await;
    write(&explicit.dash, &page(), ReportSectionKind::Summary)
        .await
        .unwrap();
    {
        let requests = explicit.server.requests.lock().unwrap();
        let (_, first) = requests
            .iter()
            .find(|(path, _)| path == "/chat/completions")
            .unwrap();
        assert_eq!(first["max_tokens"], 33_333);
    }

    let monthly = fixture(Mode::Writes).await;
    super::conversation::write_bounded(
        &monthly.dash,
        &page(),
        ReportSectionKind::Summary,
        3_000,
        0,
        None,
    )
    .await
    .unwrap();
    let requests = monthly.server.requests.lock().unwrap();
    let (_, first) = requests
        .iter()
        .find(|(path, _)| path == "/chat/completions")
        .unwrap();
    assert_eq!(first["max_tokens"], 2_000);
}

#[tokio::test]
async fn section_model_lookups_use_original_scope_and_revision() {
    let fixture = fixture(Mode::Looks).await;
    let page = page();
    write(&fixture.dash, &page, ReportSectionKind::Summary)
        .await
        .unwrap();
    let requests = fixture.server.requests.lock().unwrap();
    let (_, lookup) = requests
        .iter()
        .find(|(_, r)| r["operation"] == "document_lookup")
        .unwrap();
    assert_eq!(
        lookup["expected_history_fingerprint"],
        page.data.context.history_fingerprint
    );
    assert_eq!(
        lookup["expected_source_revision"],
        page.data.context.source_revision
    );
    for (_, request) in requests
        .iter()
        .filter(|(path, _)| path.ends_with("/source"))
    {
        assert_eq!(request["nodes"], json!(["daikon"]));
        assert_eq!(request["selection"]["projects"], json!(["mash"]));
    }
}

#[tokio::test]
async fn empty_reports_never_call_the_model() {
    let fixture = fixture(Mode::Writes).await;
    let mut page = page();
    page.data.context.chats.clear();
    assert!(
        write(&fixture.dash, &page, ReportSectionKind::Summary)
            .await
            .is_err()
    );
    assert!(fixture.server.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn every_section_of_a_report_opens_with_the_same_instructions_and_context() {
    let fixture = fixture(Mode::Writes).await;
    for kind in [ReportSectionKind::Summary, ReportSectionKind::Topics] {
        // The fixture answers with a summary, so the topics are refused once
        // written; what matters here is what each request sent.
        let _ = write(&fixture.dash, &page(), kind).await;
    }
    let requests = fixture.server.requests.lock().unwrap();
    let openings: Vec<_> = requests
        .iter()
        .filter(|(path, _)| path == "/chat/completions")
        .map(|(_, request)| {
            let messages = &request["messages"];
            let user = &messages[1]["content"];
            (
                serde_json::to_string(&messages[0]).unwrap(),
                serde_json::to_string(&user[0]).unwrap(),
                user[1]["text"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let first = &openings[0];
    let topics = openings.last().unwrap();
    // The instructions and the report's context are the same bytes for
    // every section, so a service's prompt cache can reuse them; only what
    // follows names the section asked for.
    assert!(openings.len() >= 2);
    assert_eq!((&first.0, &first.1), (&topics.0, &topics.1));
    assert!(first.1.contains("claude-code"), "{}", first.1);
    assert_eq!(first.2, "The requested section: Summary.");
    assert_eq!(topics.2, "The requested section: Topics.");
}

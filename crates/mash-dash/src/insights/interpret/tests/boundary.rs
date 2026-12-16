use super::super::{
    run,
    types::{Filters, Kind, Request},
};
use crate::{Dash, core};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy)]
enum ReplyMode {
    Success,
    Fail,
    Stale,
    /// A reasoning model spends its whole budget thinking: no reply, cut off.
    CutOff,
    /// The service wants more credits (HTTP 402).
    NoCredits,
}

struct Fixture {
    state: Arc<Dash>,
    _directory: tempfile::TempDir,
    task: tokio::task::JoinHandle<()>,
    calls: Arc<AtomicUsize>,
    observed: Arc<Mutex<Option<Value>>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn fixture(mode: ReplyMode, enabled: bool) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let revision = Arc::new(AtomicUsize::new(1));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = Arc::new(Mutex::new(None));
    let count = calls.clone();
    let capture = observed.clone();
    let changed_revision = revision.clone();
    let service = axum::Router::new().route(
        "/chat/completions",
        axum::routing::post(
            move |headers: axum::http::HeaderMap, axum::Json(body): axum::Json<Value>| {
                // The service's gateway gets the machine's credential, never
                // the model's key.
                assert_eq!(headers["authorization"], crate::tests::service::credential());
                count.fetch_add(1, Ordering::SeqCst);
                *capture.lock().unwrap() = Some(body.clone());
                let response = model_reply(&body);
                let revision = changed_revision.clone();
                async move {
                    if matches!(mode, ReplyMode::Stale) {
                        revision.fetch_add(1, Ordering::SeqCst);
                    }
                    match mode {
                        ReplyMode::Fail => {
                            return (
                                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                                axum::Json(json!({"error":"fixture failure"})),
                            );
                        }
                        ReplyMode::CutOff => {
                            return (
                                axum::http::StatusCode::OK,
                                axum::Json(json!({"choices":[{
                                    "message":{"content":"","reasoning":"thinking"},"finish_reason":"length"
                                }]})),
                            );
                        }
                        ReplyMode::NoCredits => {
                            return (
                                axum::http::StatusCode::PAYMENT_REQUIRED,
                                axum::Json(json!({"error":{"message":"account 12345 has no credits"}})),
                            );
                        }
                        ReplyMode::Success | ReplyMode::Stale => {}
                    }
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(json!({"choices":[{
                            "message":{"content":response.to_string()},"finish_reason":"stop"
                        }]})),
                    )
                }
            },
        ),
    );
    let offered = crate::tests::service::offered("fixture/model", None, 24_000, None);
    let service = analytics(crate::tests::service::gateway(offered, service), revision);
    let task = tokio::spawn(async move {
        axum::serve(listener, service).await.unwrap();
    });
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers]\n[server]\ngroup_id='fixture'\nnode_id='home'\napi_url='http://{address}'\ntoken_env='HOME'\n[assistant]\nbase_url = 'https://models.example.com/v1'\n\
             token_env = 'MASH_TEST_API_TOKEN'\nmodel = 'fixture/model'\nenabled = {enabled}\n"
        ),
    )
    .unwrap();
    let paths = core::Paths {
        config: Some(config),
        models_dir: None,
    };
    let state = Dash {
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
        state: Arc::new(state),
        _directory: directory,
        task,
        calls,
        observed,
    }
}

fn analytics(router: axum::Router, revision: Arc<AtomicUsize>) -> axum::Router {
    let source_revision = revision.clone();
    router
        .route("/v1/analytics/source", axum::routing::post(move |axum::Json(input): axum::Json<Value>| {
            let revision = source_revision.load(Ordering::SeqCst);
            async move {
                assert_eq!(input["selection"]["text"], "dialogue");
                let mut dataset = super::dataset();
                dataset.source_revision = format!("r{revision}");
                axum::Json(dataset)
            }
        }))
        .route("/v1/analytics/revision", axum::routing::post(move || {
            let revision = revision.load(Ordering::SeqCst);
            async move { axum::Json(json!({"source_revision":format!("r{revision}"),"sources":[]})) }
        }))
        .route("/v1/analytics/schema", axum::routing::get(|| async {
            axum::Json(json!({"format_version":1,"tables":[{
                "name":"chats","description":"Canonical chats","columns":[{"name":"id","type":"VARCHAR"}]
            }]}))
        }))
}

fn model_reply(body: &Value) -> Value {
    let input: Value =
        serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
    if input["kind"] == "sql" {
        return json!({"sql":"SELECT count(*) FROM chats","groups":[]});
    }
    let evidence: Vec<_> = input["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| {
            json!({
                "source_id":message["source_id"],"chat_id":message["chat_id"],
                "message_id":message["message_id"],"quote":"descriptive names"
            })
        })
        .collect();
    json!({"sql":null,"groups":[{
        "title":"Names","summary":"Descriptive names were requested.",
        "evidence":evidence,"measurements":[]
    }]})
}

fn request() -> Request {
    Request {
        kind: Kind::RepeatedInstructions,
        question: "What did I repeat?".into(),
        filters: Filters::default(),
        consent: true,
    }
}

#[tokio::test]
async fn interpretation_boundary_calls_model_once_with_selected_dialogue() {
    let fixture = fixture(ReplyMode::Success, true).await;
    let result = run(&fixture.state, request()).await.unwrap();
    assert_eq!(result.groups.len(), 1);
    assert_eq!(result.analyzed_messages, 2);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    let observed = fixture.observed.lock().unwrap();
    let body = observed.as_ref().unwrap();
    assert_eq!(body["stream"], false);
    assert!(!body.to_string().contains("private raw tool data"));
    assert!(body.get("tools").is_none());
}

#[tokio::test]
async fn interpretation_boundary_requires_consent_and_enabled_model() {
    let active = fixture(ReplyMode::Success, true).await;
    let mut denied = request();
    denied.consent = false;
    assert!(run(&active.state, denied).await.is_err());
    assert_eq!(active.calls.load(Ordering::SeqCst), 0);
    drop(active);
    let disabled = fixture(ReplyMode::Success, false).await;
    assert!(run(&disabled.state, request()).await.is_err());
    assert_eq!(disabled.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn interpretation_boundary_never_retries_model_failure() {
    let fixture = fixture(ReplyMode::Fail, true).await;
    assert!(run(&fixture.state, request()).await.is_err());
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn interpretation_boundary_names_a_cut_off_reply_and_missing_credits() {
    let cut = fixture(ReplyMode::CutOff, true).await;
    let error = run(&cut.state, request()).await.unwrap_err();
    assert_eq!(
        error.error.message,
        "Mashy ran out of room for its reply before finishing; nothing was saved and it was not retried."
    );
    assert_eq!(cut.calls.load(Ordering::SeqCst), 1);
    let unpaid = fixture(ReplyMode::NoCredits, true).await;
    let error = run(&unpaid.state, request()).await.unwrap_err();
    assert!(error.error.message.contains("needs more credits"));
    assert!(!error.error.message.contains("12345"));
    assert_eq!(unpaid.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn interpretation_boundary_rejects_changed_source_before_returning() {
    let fixture = fixture(ReplyMode::Stale, true).await;
    let error = run(&fixture.state, request()).await.unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::SourceChanged);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn interpretation_boundary_drafts_sql_using_schema_without_history() {
    let fixture = fixture(ReplyMode::Success, true).await;
    let mut input = request();
    input.kind = Kind::Sql;
    input.question = "How many chats do I have?".into();
    let result = run(&fixture.state, input).await.unwrap();
    assert_eq!(result.sql.as_deref(), Some("SELECT count(*) FROM chats"));
    assert!(result.groups.is_empty());
    assert_eq!(result.analyzed_messages, 0);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    let observed = fixture.observed.lock().unwrap();
    assert!(
        observed.as_ref().unwrap()["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("read-only PostgreSQL SELECT")
    );
    let input: Value = serde_json::from_str(
        observed.as_ref().unwrap()["messages"][1]["content"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(input["messages"], json!([]));
    assert_eq!(input["schema"]["tables"][0]["name"], "chats");
    assert!(!input.to_string().contains("descriptive names"));
}

#[tokio::test]
async fn interpretation_router_enforces_auth_origin_and_reaches_the_model() {
    let mut fixture = fixture(ReplyMode::Success, true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let state = Arc::get_mut(&mut fixture.state).unwrap();
    state.hosts = crate::allowed_hosts(address);
    state.loopback = false;
    state.access = crate::access::Access::new(Some(token));
    let router = crate::router(fixture.state.clone());
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let client = reqwest::Client::new();
    let url = format!("http://{address}/api/insights/interpret");
    let body = json!({
        "kind":"repeated_instructions","question":"What did I repeat?","consent":true
    });
    let stranger = client.post(&url).json(&body).send().await.unwrap();
    assert_eq!(stranger.status(), reqwest::StatusCode::UNAUTHORIZED);
    let foreign = client
        .post(&url)
        .bearer_auth(token)
        .header("Origin", "https://attacker.invalid")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(foreign.status(), reqwest::StatusCode::FORBIDDEN);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 0);
    let response = client
        .post(&url)
        .bearer_auth(token)
        .header("Origin", format!("http://{address}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::OK);
    let result: Value = response.json().await.unwrap();
    assert_eq!(result["analyzed_messages"], 2);
    assert_eq!(result["groups"][0]["evidence"].as_array().unwrap().len(), 2);
    assert_eq!(fixture.calls.load(Ordering::SeqCst), 1);
    task.abort();
}

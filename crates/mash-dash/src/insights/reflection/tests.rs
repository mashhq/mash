//! Generate with Mashy against a made-up service: the history service and
//! Insights runtime answer with the made-up November of
//! `insights/tests/test_reflection.py`, and a fake model writes about it.
use super::{CHANGES_HERE, Period, generate, model};
use crate::{Dash, core};
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

const FIXTURE: &str = include_str!("../../../../../app/core/insights/reflection_fixture.json");

#[derive(Clone, Copy)]
enum Mode {
    /// The model writes a valid reflection and Mash keeps it.
    Writes,
    /// The model service fails.
    Fails,
    /// The model answers with something that is not a reflection.
    Rambles,
    /// The model writes one, and Mash's checks turn it down.
    Misquotes,
}

struct Fixture {
    state: Arc<Dash>,
    _directory: tempfile::TempDir,
    task: tokio::task::JoinHandle<()>,
    model_calls: Arc<AtomicUsize>,
    asked: Arc<Mutex<Option<Value>>>,
    runtime: Arc<Mutex<Vec<Value>>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What the model writes: the fixture's own writeup, its words only.
fn draft() -> Value {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut writeup = fixture["result"]["writeup"].clone();
    let fields = writeup.as_object_mut().unwrap();
    for claimed in [
        "kind",
        "format_version",
        "period",
        "source_revision",
        "generated_by",
        "generated_at",
    ] {
        fields.remove(claimed);
    }
    writeup
}

fn completion(content: &str) -> Json<Value> {
    Json(json!({"choices":[{"message":{"content":content},"finish_reason":"stop"}]}))
}

fn model(mode: Mode, calls: Arc<AtomicUsize>, asked: Arc<Mutex<Option<Value>>>) -> Router {
    Router::new().route(
        "/chat/completions",
        post(
            move |headers: axum::http::HeaderMap, Json(body): Json<Value>| async move {
                assert!(headers.contains_key("authorization"));
                calls.fetch_add(1, Ordering::SeqCst);
                *asked.lock().unwrap() = Some(body);
                match mode {
                    Mode::Fails => (
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({"error": "fixture failure"})),
                    ),
                    Mode::Rambles => (
                        axum::http::StatusCode::OK,
                        completion("What a month you had!"),
                    ),
                    Mode::Writes | Mode::Misquotes => (
                        axum::http::StatusCode::OK,
                        completion(&format!("```json\n{}\n```", draft())),
                    ),
                }
            },
        ),
    )
}

fn history(mode: Mode, seen: Arc<Mutex<Vec<Value>>>) -> Router {
    Router::new()
        .route("/v1/analytics/source", post(|| async {
            Json(json!({
                "format_version":1, "source_revision":"revision-1",
                "sources":[], "chats":[], "messages":[], "turns":[], "memories":[], "evidence":[]
            }))
        }))
        .route("/v1/analytics/query", post(|| async {
            Json(json!({
                "columns":[{"name":"source_id","type":"TEXT"},{"name":"chat_id","type":"TEXT"},{"name":"interruptions","type":"INT8"}],
                "rows":[], "truncated":false, "warnings":[],
                "provenance":{"source_revision":"revision-1","sources":[],"sql":"","parameters":{},"executed_at":"now","scope":null,"excluded_undated_messages":0}
            }))
        }))
        .route("/v1/analytics/runtime", post(move |Json(request): Json<Value>| async move {
            let saving = !request["writeup"].is_null();
            seen.lock().unwrap().push(request);
            if saving && matches!(mode, Mode::Misquotes) {
                return Json(json!({"ok":false,"error":{
                    "code":"invalid_writeup",
                    "message":"observations[0].evidence[0]: quote is not in that message; copy its exact words."
                }}));
            }
            let mut answer: Value = serde_json::from_str(FIXTURE).unwrap();
            if !saving {
                answer["result"]["writeup"] = Value::Null;
                answer["result"]["writeup_state"] = json!("none");
            }
            Json(answer)
        }))
}

async fn fixture(mode: Mode, enabled: bool) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let model_calls = Arc::new(AtomicUsize::new(0));
    let asked = Arc::new(Mutex::new(None));
    let runtime = Arc::new(Mutex::new(Vec::new()));
    let service =
        model(mode, model_calls.clone(), asked.clone()).merge(history(mode, runtime.clone()));
    let task = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers]\n[server]\ngroup_id='fixture'\nnode_id='home'\napi_url='http://{address}'\ntoken_env='HOME'\n\
             [assistant]\nbase_url = 'http://{address}'\ntoken_env = 'MASH_TEST_API_TOKEN'\nmodel = 'fixture/model'\nenabled = {enabled}\n"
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
    };
    Fixture {
        state: Arc::new(state),
        _directory: directory,
        task,
        model_calls,
        asked,
        runtime,
    }
}

fn november() -> Period {
    Period {
        start: "2026-11-01T00:00:00-04:00".into(),
        end: "2026-12-01T00:00:00-05:00".into(),
        tz: "America/New_York".into(),
    }
}

#[tokio::test]
async fn generating_asks_the_model_once_and_saves_the_writeup_as_mashys() {
    let fixture = fixture(Mode::Writes, true).await;
    let reflection = generate(&fixture.state, november()).await.unwrap();
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
    assert!(reflection.writeup.is_some());
    // The model read the measured context, as data, and nothing else.
    let asked = fixture.asked.lock().unwrap().clone().unwrap();
    assert_eq!(asked["stream"], false);
    assert!(asked.get("tools").is_none());
    let instructions = asked["messages"][0]["content"].as_str().unwrap();
    assert!(instructions.contains("Never score, rank or compare"));
    let input: Value =
        serde_json::from_str(asked["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(input["kind"], "reflection_context");
    assert_eq!(input["period"]["time_zone"], "America/New_York");
    // Read, then saved: Mash, not the reply, says who wrote it and for when.
    let runtime = fixture.runtime.lock().unwrap();
    assert_eq!(runtime.len(), 2);
    assert!(runtime[0]["writeup"].is_null());
    let saved = &runtime[1]["writeup"];
    assert_eq!(runtime[1]["operation"], "reflection");
    assert_eq!(
        saved["generated_by"],
        json!({"via":"mashy","agent":null,"model":"fixture/model"})
    );
    assert_eq!(saved["period"]["start"], "2026-11-01T00:00:00-04:00");
    assert_eq!(saved["source_revision"], "revision-1");
    assert_eq!(saved["headline"], "A month of billing fixes");
    assert!(
        saved["topics"]
            .as_array()
            .unwrap()
            .iter()
            .all(|topic| topic["share"].is_null())
    );
    assert!(saved["generated_at"].as_str().unwrap().ends_with('Z'));
}

#[tokio::test]
async fn generating_needs_mashy_on_and_asks_nothing_otherwise() {
    let fixture = fixture(Mode::Writes, false).await;
    let error = generate(&fixture.state, november()).await.unwrap_err();
    assert!(error.error.message.contains("Enable Mashy"));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 0);
    assert!(fixture.runtime.lock().unwrap().is_empty());
}

#[tokio::test]
async fn generating_never_retries_a_failed_or_unreadable_reply_and_saves_nothing() {
    for mode in [Mode::Fails, Mode::Rambles] {
        let fixture = fixture(mode, true).await;
        assert!(generate(&fixture.state, november()).await.is_err());
        assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
        // Only the read reached the runtime.
        assert_eq!(fixture.runtime.lock().unwrap().len(), 1);
    }
}

#[tokio::test]
async fn generating_reports_a_writeup_mash_turned_down_without_retrying() {
    let fixture = fixture(Mode::Misquotes, true).await;
    let error = generate(&fixture.state, november()).await.unwrap_err();
    assert!(
        error
            .error
            .message
            .starts_with("Mashy's reflection did not pass Mash's checks")
    );
    assert!(error.error.message.contains("observations[0].evidence[0]"));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
    assert_eq!(fixture.runtime.lock().unwrap().len(), 2);
}

#[test]
fn a_reply_is_read_only_as_a_reflection_draft() {
    assert!(model::read(&draft().to_string()).is_ok());
    for reply in [
        "not JSON".to_owned(),
        "{}".to_owned(),
        json!({"headline": "Only a headline"}).to_string(),
    ] {
        let error = model::read(&reply).err().unwrap();
        assert!(error.error.message.contains("not retried"));
    }
    let mut extra = draft();
    extra["topics"][0]["mood"] = json!("great");
    assert!(model::read(&extra.to_string()).is_err());
}

#[tokio::test]
async fn generating_is_a_change_held_to_sign_in_origin_and_services_access() {
    let mut fixture = fixture(Mode::Writes, true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let state = Arc::get_mut(&mut fixture.state).unwrap();
    state.hosts = crate::allowed_hosts(address);
    state.loopback = false;
    state.access = crate::access::Access::new(Some(token));
    let router = crate::router(fixture.state.clone());
    let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let client = reqwest::Client::new();
    let url = format!("http://{address}/api/insights/reflection/generate");
    let body = json!({"start":"2026-11-01T00:00:00-04:00","end":"2026-12-01T00:00:00-05:00","tz":"America/New_York"});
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
    let send = |body: Value| {
        client
            .post(&url)
            .bearer_auth(token)
            .header("Origin", format!("http://{address}"))
            .json(&body)
            .send()
    };
    let unnamed = send(json!({"start": "2026-11-01T00:00:00-04:00"}))
        .await
        .unwrap();
    assert_eq!(unnamed.status(), reqwest::StatusCode::BAD_REQUEST);
    // Beyond loopback, without a services configuration, nothing is written.
    let remote = send(body).await.unwrap();
    assert_eq!(remote.status(), reqwest::StatusCode::BAD_REQUEST);
    let answer: Value = remote.json().await.unwrap();
    assert_eq!(answer["error"]["message"], CHANGES_HERE);
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 0);
    assert!(fixture.runtime.lock().unwrap().is_empty());
    task.abort();
}

//! A reflection reads the period's dialogue and interruption counts from the
//! service, hands them to the runtime unchanged and reads its answer typed.
use super::{Request, Response, analysis, reflection, run};
use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The runtime's answer for the made-up November in `insights/tests/test_reflection.py`.
const FIXTURE: &str = include_str!("reflection_fixture.json");

type Seen = Arc<Mutex<Vec<(&'static str, Value)>>>;

fn revision() -> String {
    serde_json::from_str::<Value>(FIXTURE).unwrap()["result"]["context"]["source_revision"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn source(State(seen): State<Seen>, Json(request): Json<Value>) -> Json<Value> {
    seen.lock().unwrap().push(("source", request));
    Json(json!({
        "format_version":1, "source_revision":revision(),
        "sources":[], "chats":[], "messages":[], "turns":[], "memories":[], "evidence":[]
    }))
}

async fn query(State(seen): State<Seen>, Json(request): Json<Value>) -> Json<Value> {
    seen.lock().unwrap().push(("query", request));
    Json(json!({
        "columns":[{"name":"source_id","type":"TEXT"},{"name":"chat_id","type":"TEXT"},{"name":"interruptions","type":"INT8"}],
        "rows":[["s-desk","web",2]], "truncated":false, "warnings":[],
        "provenance":{"source_revision":revision(),"sources":[],"sql":"","parameters":{},"executed_at":"now","scope":null,"excluded_undated_messages":0}
    }))
}

async fn runtime(State(seen): State<Seen>, Json(request): Json<Value>) -> Json<Value> {
    seen.lock().unwrap().push(("runtime", request));
    Json(serde_json::from_str(FIXTURE).unwrap())
}

async fn current(State(seen): State<Seen>, Json(request): Json<Value>) -> Json<Value> {
    seen.lock().unwrap().push(("revision", request));
    Json(json!({"source_revision":revision(), "sources":[]}))
}

fn options(action: analysis::Action) -> analysis::Options {
    analysis::Options {
        action,
        selection: analysis::Selection {
            start: Some("2026-11-01T00:00:00-04:00".into()),
            end: Some("2026-12-01T00:00:00-05:00".into()),
            ..analysis::Selection::default()
        },
        time_zone: Some("America/New_York".into()),
        ..analysis::Options::reflection()
    }
}

fn writeup() -> Box<reflection::Writeup> {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    serde_json::from_value(fixture["result"]["writeup"].clone()).unwrap()
}

async fn reflect(
    request: analysis::Options,
) -> (reflection::Reflection, Vec<(&'static str, Value)>) {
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
        .route("/v1/analytics/source", post(source))
        .route("/v1/analytics/query", post(query))
        .route("/v1/analytics/runtime", post(runtime))
        .route("/v1/analytics/revision", post(current))
        .with_state(seen.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let answer = run(
        &configuration,
        Request::Analysis(analysis::Query {
            nodes: Some(vec!["laptop".into()]),
            request,
        }),
    )
    .await
    .unwrap();
    server.abort();
    let Response::Analysis(result) = answer else {
        panic!("expected an analysis answer")
    };
    let analysis::Result::ReflectionResult(reflection) = *result else {
        panic!("expected a reflection")
    };
    let seen = seen.lock().unwrap().clone();
    (*reflection, seen)
}

#[tokio::test]
async fn reflection_reads_dialogue_and_interruptions_and_passes_them_on() {
    let (reflection, seen) = reflect(options(analysis::Action::Reflection)).await;
    assert_eq!(reflection.writeup_state, reflection::WriteupState::Current);
    assert_eq!(reflection.context.numbers.prompts, 4);
    assert_eq!(reflection.writeup.unwrap().topics[0].share, Some(0.5));
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["source", "query", "runtime", "revision"]);
    let selection = &seen[0].1["selection"];
    assert_eq!(selection["text"], "dialogue");
    assert_eq!(selection["start"], 1_793_505_600_000_i64);
    assert_eq!(selection["end"], 1_796_101_200_000_i64);
    assert_eq!(seen[1].1["parameters"]["from"], "2026-11-01T00:00:00-04:00");
    let runtime = &seen[2].1;
    assert_eq!(runtime["operation"], "reflection");
    assert_eq!(runtime["period"]["time_zone"], "America/New_York");
    assert_eq!(runtime["nodes"], json!(["laptop"]));
    assert_eq!(
        runtime["interruptions"],
        json!([{"source_id":"s-desk","chat_id":"web","count":2}])
    );
    assert_eq!(runtime["writeup"], Value::Null);
}

#[tokio::test]
async fn saving_sends_the_writeup_and_skips_the_freshness_check() {
    let mut request = options(analysis::Action::ReflectionSave);
    request.writeup = Some(writeup());
    let (_, seen) = reflect(request).await;
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["source", "query", "runtime"]);
    assert_eq!(seen[2].1["writeup"]["kind"], "reflection");
    assert_eq!(seen[2].1["writeup"]["topics"].as_array().unwrap().len(), 3);
}

#[test]
fn reflection_requests_name_what_they_lack() {
    let mut missing_zone = options(analysis::Action::Reflection);
    missing_zone.time_zone = None;
    let error = analysis::validate(&missing_zone).unwrap_err();
    assert!(error.error.message.contains("time_zone"));
    let save_without_writeup = options(analysis::Action::ReflectionSave);
    assert!(
        analysis::validate(&save_without_writeup)
            .unwrap_err()
            .error
            .message
            .contains("writeup")
    );
    let mut read_with_writeup = options(analysis::Action::Reflection);
    read_with_writeup.writeup = Some(writeup());
    assert!(analysis::validate(&read_with_writeup).is_err());
    let mut topics = options(analysis::Action::Topics);
    topics.writeup = None;
    assert!(analysis::validate(&topics).is_err());
}

#[test]
fn reflection_types_refuse_unknown_fields_and_saving_writes() {
    let mut value: Value = serde_json::from_str(FIXTURE).unwrap();
    value["result"]["writeup"]["mood"] = json!("great");
    assert!(serde_json::from_value::<reflection::Reflection>(value["result"].clone()).is_err());
    let read = crate::core::Operation::Analytics(Request::Analysis(analysis::Query {
        nodes: None,
        request: options(analysis::Action::Reflection),
    }));
    assert!(!read.writes());
    let mut save = options(analysis::Action::ReflectionSave);
    save.writeup = Some(writeup());
    let save = crate::core::Operation::Analytics(Request::Analysis(analysis::Query {
        nodes: None,
        request: save,
    }));
    assert!(save.writes());
}

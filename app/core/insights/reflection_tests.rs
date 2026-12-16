//! A reflection reads the period's dialogue, interruption counts and memory from the
//! service, hands them to the runtime unchanged and reads its answer typed.
//! First it asks the runtime for the facts kept under the period's fingerprint.
use super::{Request, Response, analysis, reflection, run};
use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// The runtime's answer for the made-up November in `insights/tests/test_reflection.py`.
const FIXTURE: &str = include_str!("reflection_fixture.json");

/// What the made-up service and runtime saw, and what they answer.
#[derive(Clone, Default)]
struct Mock {
    seen: Arc<Mutex<Vec<(&'static str, Value)>>>,
    /// Each fingerprint query's row, in turn; none is a service without them.
    fingerprints: Arc<Mutex<VecDeque<Value>>>,
    /// The runtime's answer to a request for kept facts.
    kept: Arc<Mutex<Value>>,
    /// The period's memory records, in turn for each read of them; none is a
    /// service from before the memory views.
    memory: Arc<Mutex<VecDeque<Value>>>,
}

impl Mock {
    fn with(fingerprints: &[Value], kept: Value) -> Self {
        let mock = Self::default();
        mock.fingerprints
            .lock()
            .unwrap()
            .extend(fingerprints.iter().cloned());
        *mock.kept.lock().unwrap() = kept;
        mock
    }
}

fn revision() -> String {
    serde_json::from_str::<Value>(FIXTURE).unwrap()["result"]["context"]["source_revision"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn fingerprint_row(messages: i64) -> Value {
    json!([messages, "-12", 2, "34", "5"])
}

async fn source(State(mock): State<Mock>, Json(request): Json<Value>) -> Json<Value> {
    mock.seen.lock().unwrap().push(("source", request));
    Json(json!({
        "format_version":1, "source_revision":revision(),
        "sources":[], "chats":[], "messages":[], "turns":[], "memories":[], "evidence":[]
    }))
}

fn result_set(columns: &Value, rows: &Value) -> Value {
    json!({
        "columns":columns, "rows":rows, "truncated":false, "warnings":[],
        "provenance":{"source_revision":revision(),"sources":[],"sql":"","parameters":{},"executed_at":"now","scope":null,"excluded_undated_messages":1}
    })
}

async fn query(State(mock): State<Mock>, Json(request): Json<Value>) -> axum::response::Response {
    use axum::response::IntoResponse;
    if request["sql"] == crate::analytics::REFLECTION_FINGERPRINT {
        mock.seen.lock().unwrap().push(("fingerprint", request));
        let Some(row) = mock.fingerprints.lock().unwrap().pop_front() else {
            let error = json!({"error":{"kind":"usage","message":"unsupported analytical expression, function or type"}});
            return (axum::http::StatusCode::BAD_REQUEST, Json(error)).into_response();
        };
        let column = |name: &str, kind: &str| json!({"name":name,"type":kind});
        let columns = json!([
            column("messages", "INT8"),
            column("message_hash", "TEXT"),
            column("chats", "INT8"),
            column("chat_hash", "TEXT"),
            column("source_hash", "TEXT")
        ]);
        return Json(result_set(&columns, &json!([row]))).into_response();
    }
    if request["sql"] == crate::analytics::REFLECTION_MEMORY_LINKS
        || request["sql"] == crate::analytics::REFLECTION_MEMORY_READS
    {
        return Json(result_set(&json!([]), &json!([]))).into_response();
    }
    if request["sql"] == crate::analytics::REFLECTION_MEMORY {
        // Read without a selection, which would hide records saved in chats
        // with no message in the period.
        assert_eq!(request.get("selection"), None);
        assert_eq!(request["parameters"]["to"], "2026-12-01T00:00:00-05:00");
        let Some(rows) = mock.memory.lock().unwrap().pop_front() else {
            let error = json!({"error":{"kind":"usage","message":"unknown analytical table"}});
            return (axum::http::StatusCode::BAD_REQUEST, Json(error)).into_response();
        };
        return Json(result_set(&json!([]), &rows)).into_response();
    }
    mock.seen.lock().unwrap().push(("query", request));
    Json(result_set(
        &json!([{"name":"source_id","type":"TEXT"},{"name":"chat_id","type":"TEXT"},{"name":"interruptions","type":"INT8"}]),
        &json!([["s-desk","web",2]]),
    ))
    .into_response()
}

async fn runtime(State(mock): State<Mock>, Json(request): Json<Value>) -> Json<Value> {
    let kept = request["operation"] == "reflection_facts";
    let prompts = request["operation"] == "reflection_prompts";
    mock.seen
        .lock()
        .unwrap()
        .push((if kept { "kept" } else { "runtime" }, request));
    if kept {
        return Json(mock.kept.lock().unwrap().clone());
    }
    if prompts {
        let reference = json!({"source_id": "s-desk", "chat_id": "web", "message_id": "m2"});
        return Json(json!({"ok": true, "result": {
            "kind": "reflection_prompts_result",
            "prompts": 1,
            "candidates": [{"ref": reference, "agent_said": "Done.", "person_wrote": "No, the other one"}]
        }}));
    }
    Json(serde_json::from_str(FIXTURE).unwrap())
}

async fn current(State(mock): State<Mock>, Json(request): Json<Value>) -> Json<Value> {
    mock.seen.lock().unwrap().push(("revision", request));
    Json(json!({"source_revision":revision(), "sources":[]}))
}

fn options() -> analysis::Options {
    analysis::Options {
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

async fn reflect(request: Request) -> (reflection::Reflection, Vec<(&'static str, Value)>) {
    reflect_with(request, Mock::default()).await
}

async fn reflect_with(
    request: Request,
    mock: Mock,
) -> (reflection::Reflection, Vec<(&'static str, Value)>) {
    let (answer, seen) = serve(request, mock).await;
    let reflection = match answer {
        Response::Reflection(reflection) => *reflection,
        Response::Analysis(result) => {
            let analysis::Result::ReflectionResult(reflection) = *result else {
                panic!("expected a reflection")
            };
            *reflection
        }
        _ => panic!("expected a reflection"),
    };
    (reflection, seen)
}

async fn serve(request: Request, mock: Mock) -> (Response, Vec<(&'static str, Value)>) {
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
        .with_state(mock.clone());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let answer = run(&configuration, request).await.unwrap();
    server.abort();
    let seen = mock.seen.lock().unwrap().clone();
    (answer, seen)
}

fn read() -> Request {
    Request::Analysis(Box::new(analysis::Query {
        nodes: Some(vec!["laptop".into()]),
        request: options(),
    }))
}

fn save() -> Request {
    Request::ReflectionSave(Box::new(reflection::Save {
        nodes: Some(vec!["laptop".into()]),
        writeup: writeup(),
    }))
}

#[tokio::test]
async fn reflection_reads_dialogue_and_interruptions_and_passes_them_on() {
    // A service without fingerprints: the period is read as it always was.
    let (reflection, seen) = reflect(read()).await;
    assert_eq!(reflection.writeup_state, reflection::WriteupState::Current);
    assert_eq!(reflection.context.numbers.prompts, 4);
    assert_eq!(reflection.writeup.unwrap().topics[0].share, Some(0.5));
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["fingerprint", "source", "query", "runtime"]);
    let selection = &seen[1].1["selection"];
    assert_eq!(selection["text"], "dialogue");
    assert_eq!(selection["start"], 1_793_505_600_000_i64);
    assert_eq!(selection["end"], 1_796_101_200_000_i64);
    assert_eq!(seen[2].1["parameters"]["from"], "2026-11-01T00:00:00-04:00");
    let runtime = &seen[3].1;
    assert_eq!(runtime["operation"], "reflection");
    assert_eq!(runtime["period"]["time_zone"], "America/New_York");
    assert_eq!(runtime["nodes"], json!(["laptop"]));
    assert_eq!(
        runtime["interruptions"],
        json!([{"source_id":"s-desk","chat_id":"web","count":2}])
    );
    assert_eq!(runtime["writeup"], Value::Null);
    assert!(runtime.get("fingerprint").is_none());
    assert!(runtime.get("pushback").is_none());
}

fn pushback() -> reflection::Pushback {
    reflection::Pushback {
        service: reflection::DecisionService::Typesafe,
        model: "jev-latest".into(),
        scorer: "scorer-1".into(),
        threshold: 0.5,
        input_tokens: 575,
        scores: vec![reflection::PromptScore {
            reference: reflection::MessageRef {
                source_id: "s-desk".into(),
                chat_id: "web".into(),
                message_id: "m2".into(),
            },
            score: 0.9,
            input: Some("input-1".into()),
        }],
        skipped: None,
    }
}

#[tokio::test]
async fn scores_are_sent_with_a_fresh_read_never_answered_from_kept_facts() {
    let kept = serde_json::from_str::<Value>(FIXTURE).unwrap();
    let request = Request::ReflectionScored(Box::new(reflection::Scored {
        scope: None,
        nodes: Some(vec!["laptop".into()]),
        period: reflection::period(&options()).unwrap(),
        pushback: pushback(),
    }));
    let (reflection, seen) = reflect_with(
        request,
        Mock::with(&[fingerprint_row(3), fingerprint_row(3)], kept),
    )
    .await;
    assert!(reflection.context.friction.is_some());
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "fingerprint",
            "kept",
            "source",
            "query",
            "fingerprint",
            "runtime"
        ]
    );
    let runtime = &seen[5].1;
    assert_eq!(runtime["pushback"]["scores"][0]["score"], 0.9);
    assert_eq!(runtime["pushback"]["scores"][0]["input"], "input-1");
    assert_eq!(runtime["pushback"]["service"], "typesafe");
    assert!(runtime["pushback"].get("skipped").is_none());
    assert_eq!(runtime["fingerprint"], "3:1:3:-12:2:34:5:-");
}

#[tokio::test]
async fn candidate_prompts_are_read_from_the_periods_dialogue() {
    let request = Request::ReflectionPrompts(Box::new(reflection::Prompts {
        scope: None,
        expected_source_revision: None,
        nodes: None,
        period: reflection::period(&options()).unwrap(),
        limit: 6000,
        scorer: Some("pushback-1".into()),
    }));
    let (answer, seen) = serve(request, Mock::default()).await;
    let Response::ReflectionPrompts(found) = answer else {
        panic!("expected candidates")
    };
    assert_eq!(found.prompts, 1);
    assert_eq!(found.candidates[0].person_wrote, "No, the other one");
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["source", "runtime"]);
    assert_eq!(seen[0].1["selection"]["text"], "dialogue");
    let runtime = &seen[1].1;
    assert_eq!(runtime["operation"], "reflection_prompts");
    assert_eq!(runtime["limit"], 6000);
    assert_eq!(runtime["scorer"], "pushback-1");
    assert_eq!(runtime["period"]["time_zone"], "America/New_York");
}

#[tokio::test]
async fn scoped_candidates_keep_every_filter_and_check_the_report_revision() {
    let prepared = super::document_sections_tests::prepared();
    let scope = prepared.report.definition.scope;
    let request = Request::ReflectionPrompts(Box::new(reflection::Prompts {
        scope: Some(scope.clone()),
        expected_source_revision: Some(revision()),
        nodes: Some(vec!["ignored-outside-report".into()]),
        period: prepared.period,
        limit: 6000,
        scorer: Some("pushback-1".into()),
    }));
    let (_, seen) = serve(request, Mock::default()).await;
    assert_eq!(
        seen.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        ["revision", "source", "runtime", "revision"]
    );
    assert_eq!(seen[0].1["nodes"], json!(["daikon"]));
    assert_eq!(seen[3].1["nodes"], json!(["daikon"]));
    let source = &seen[1].1;
    for (name, value) in [
        ("projects", json!(["mash"])),
        ("agents", json!(["codex"])),
        ("exporters", json!(["hermes-engineer"])),
        ("sources", json!(["source-a"])),
    ] {
        assert_eq!(source["selection"][name], value);
    }
    assert_eq!(source["selection"]["start"], 1_793_505_600_000_i64);
    assert_eq!(source["selection"]["end"], 1_796_101_200_000_i64);
    assert_eq!(seen[2].1["scope"], serde_json::to_value(scope).unwrap());
    assert_eq!(seen[2].1["nodes"], json!(["daikon"]));
}

#[tokio::test]
async fn saving_reads_the_writeups_period_and_sends_the_writeup() {
    let (_, seen) = reflect(save()).await;
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["fingerprint", "source", "query", "runtime"]);
    assert_eq!(seen[1].1["selection"]["start"], 1_793_505_600_000_i64);
    assert_eq!(seen[1].1["nodes"], json!(["laptop"]));
    let runtime = &seen[3].1;
    assert_eq!(runtime["period"]["time_zone"], "America/New_York");
    assert_eq!(runtime["writeup"]["kind"], "reflection");
    assert_eq!(runtime["writeup"]["topics"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn kept_facts_for_the_periods_fingerprint_are_served_without_reading_it() {
    let kept = serde_json::from_str::<Value>(FIXTURE).unwrap();
    let (reflection, seen) = reflect_with(read(), Mock::with(&[fingerprint_row(3)], kept)).await;
    assert_eq!(reflection.writeup_state, reflection::WriteupState::Current);
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["fingerprint", "kept"]);
    let scope = &seen[0].1["selection"];
    assert_eq!(scope["start"], 1_793_505_600_000_i64);
    assert_eq!(scope["end"], 1_796_101_200_000_i64);
    assert_eq!(seen[0].1["nodes"], json!(["laptop"]));
    let asked = &seen[1].1;
    assert_eq!(asked["fingerprint"], "3:1:3:-12:2:34:5:-");
    assert_eq!(asked["nodes"], json!(["laptop"]));
    assert_eq!(asked["period"]["time_zone"], "America/New_York");
}

#[tokio::test]
async fn a_miss_reads_the_period_and_keeps_its_facts_under_the_fingerprint() {
    let miss = json!({"ok": true, "result": null});
    let (_, seen) = reflect_with(
        read(),
        Mock::with(&[fingerprint_row(3), fingerprint_row(3)], miss.clone()),
    )
    .await;
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "fingerprint",
            "kept",
            "source",
            "query",
            "fingerprint",
            "runtime"
        ]
    );
    assert_eq!(seen[5].1["fingerprint"], "3:1:3:-12:2:34:5:-");
    // History that changed while it was read is not kept under either.
    let (_, seen) = reflect_with(
        read(),
        Mock::with(&[fingerprint_row(3), fingerprint_row(4)], miss),
    )
    .await;
    assert!(seen.last().unwrap().1.get("fingerprint").is_none());
}

#[tokio::test]
async fn saving_never_serves_kept_facts_but_keeps_them() {
    let kept = serde_json::from_str::<Value>(FIXTURE).unwrap();
    let (_, seen) = reflect_with(
        save(),
        Mock::with(&[fingerprint_row(3), fingerprint_row(3)], kept),
    )
    .await;
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(
        names,
        [
            "fingerprint",
            "kept",
            "source",
            "query",
            "fingerprint",
            "runtime"
        ]
    );
    let runtime = &seen[5].1;
    assert_eq!(runtime["writeup"]["kind"], "reflection");
    assert_eq!(runtime["fingerprint"], "3:1:3:-12:2:34:5:-");
}

#[tokio::test]
async fn a_runtime_without_kept_facts_reads_the_period_as_before() {
    let refused = json!({"ok": false, "error": {"code": "invalid_request", "message": "no"}});
    let (reflection, seen) = reflect_with(read(), Mock::with(&[fingerprint_row(3)], refused)).await;
    assert_eq!(reflection.writeup_state, reflection::WriteupState::Current);
    let names: Vec<_> = seen.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["fingerprint", "kept", "source", "query", "runtime"]);
    assert!(seen[4].1.get("fingerprint").is_none());
}

/// A record of the period as the memory query returns it.
fn memory_row(revision: i64) -> Value {
    json!([[
        "s-laptop",
        "laptop",
        "record-1",
        revision,
        "decision",
        "Deploy from main",
        "accepted",
        "established",
        "github.com/acme/atlas",
        "codex",
        1_794_000_000_000_i64,
        null,
        "web",
        "m2",
        "from main"
    ]])
}

#[tokio::test]
async fn the_periods_memory_is_sent_and_names_its_fingerprint() {
    let miss = json!({"ok": true, "result": null});
    let mock = Mock::with(&[fingerprint_row(3), fingerprint_row(3)], miss.clone());
    mock.memory
        .lock()
        .unwrap()
        .extend([memory_row(1), memory_row(1)]);
    let (_, seen) = reflect_with(read(), mock).await;
    let runtime = &seen.last().unwrap().1;
    assert_eq!(runtime["memory"]["links"], json!([]));
    let record = &runtime["memory"]["records"][0];
    assert_eq!(record["id"], "record-1");
    assert_eq!(record["first_saved_at"], 1_794_000_000_000_i64);
    assert_eq!(
        record["evidence"],
        json!({"chat_id": "web", "message_id": "m2", "quote": "from main"})
    );
    let kept = runtime["fingerprint"].as_str().unwrap();
    let term = kept.strip_prefix("3:1:3:-12:2:34:5:").unwrap();
    assert_eq!(term.len(), 32);
    // The kept facts were asked for under the same name.
    assert_eq!(seen[1].1["fingerprint"], kept);

    // A record revised while the period was read: nothing is kept.
    let mock = Mock::with(&[fingerprint_row(3), fingerprint_row(3)], miss.clone());
    mock.memory
        .lock()
        .unwrap()
        .extend([memory_row(1), memory_row(2)]);
    let (_, seen) = reflect_with(read(), mock).await;
    let runtime = &seen.last().unwrap().1;
    assert_eq!(runtime["memory"]["records"][0]["revision"], 2);
    assert!(runtime.get("fingerprint").is_none());

    // A service without the memory views: the reflection is read without it.
    let (_, seen) = reflect_with(
        read(),
        Mock::with(&[fingerprint_row(3), fingerprint_row(3)], miss),
    )
    .await;
    assert!(seen.last().unwrap().1.get("memory").is_none());
}

#[test]
fn reflection_requests_name_what_they_lack() {
    let mut missing_zone = options();
    missing_zone.time_zone = None;
    let error = analysis::validate(&missing_zone).unwrap_err();
    assert!(error.error.message.contains("time_zone"));
    // The same zone also counts a theme analysis's days; a name the zone
    // database does not know is refused.
    let mut topics = options();
    topics.action = analysis::Action::Topics;
    assert!(analysis::validate(&topics).is_ok());
    topics.time_zone = Some("Mars/Base".into());
    assert!(analysis::validate(&topics).is_err());
    // Saving is not an analysis action.
    let saving = json!({"action": "reflection_save"});
    assert!(serde_json::from_value::<analysis::Options>(saving).is_err());
}

#[test]
fn reflection_types_refuse_unknown_fields_and_only_saving_writes() {
    let mut value: Value = serde_json::from_str(FIXTURE).unwrap();
    value["result"]["writeup"]["mood"] = json!("great");
    assert!(serde_json::from_value::<reflection::Reflection>(value["result"].clone()).is_err());
    assert!(!crate::core::Operation::Analytics(read()).writes());
    assert!(crate::core::Operation::Analytics(save()).writes());
    let wire = serde_json::to_value(save()).unwrap();
    assert_eq!(wire["operation"], "reflection_save");
    assert_eq!(wire["writeup"]["kind"], "reflection");
}

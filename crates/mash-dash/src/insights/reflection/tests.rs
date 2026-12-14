//! Mashy writing a month against a made-up service: the history service and
//! Insights runtime answer with the made-up November of
//! `insights/tests/test_reflection.py`, and a fake model writes about it.
use super::{Asked, Period, generate, reply, writing};
use crate::{Dash, core};
use axum::{Json, Router, routing::post};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const FIXTURE: &str = include_str!("../../../../../app/core/insights/reflection_fixture.json");
const MISQUOTED: &str = "observations[0].evidence[0]: quote is not in that message; copy its exact words.\nfrictions[0].evidence[1]: is not a message of this period.";

#[derive(Clone, Copy)]
enum Mode {
    /// The model writes a valid reflection and Mash keeps it.
    Writes,
    /// As `Writes`, after a pause long enough for other requests to arrive.
    WritesSlowly,
    /// The model asks for lookups for as long as it is offered them, then writes.
    Looks,
    /// The model service fails.
    Fails,
    /// The endpoint refuses structured outputs; never fall back or retry.
    UnsupportedSchema,
    /// The model answers with something that is not a reflection, every time.
    Rambles,
    /// The model's draft and its correction are not reflections; after
    /// that, it writes.
    RamblesThenWrites,
    /// As `Scores`, but the model answers as in `Rambles`.
    ScoresThenRambles,
    /// Mash's checks turn the first draft down, and accept the correction.
    MisquotesOnce,
    /// Mash's checks turn every draft down.
    Misquotes,
    /// A reasoning model spends its whole budget thinking.
    CutOff,
    /// The service wants more credits (HTTP 402).
    NoCredits,
    /// The month has [`MONTH_CHATS`] chats; the first draft assigns two of
    /// them, and the correction all.
    LeavesChatsOutOnce,
    /// As `LeavesChatsOutOnce`, but the correction still assigns two.
    LeavesChatsOut,
    /// `[decisions]` is configured, and the month's one candidate prompt
    /// already has a kept score by its scorer.
    Judged,
    /// `[decisions]` is configured and the month was scored before; since
    /// then it gained one prompt, the only candidate the runtime names.
    OneNew,
    /// As `Scores`, but the decision service answers the first prompt and
    /// then says the account is out of credits.
    Refuses,
    /// `[decisions]` is configured with a bound of one prompt, and the month
    /// has more.
    TooManyPrompts,
    /// `[decisions]` is configured, the month has two candidate prompts and
    /// the made-up decision service scores them; the runtime keeps the
    /// scores for every later read, as Mash Insights does.
    Scores,
    /// As `Scores` with no candidates, but the runtime answers the scored
    /// read without friction, as when its scores were not kept.
    ScoresLost,
}

/// The candidates the runtime names in `Scores`.
fn candidates() -> Value {
    json!([
        {"ref":{"source_id":"s-laptop","chat_id":"billing","message_id":"billing-m3"},
         "agent_said":"Done.","person_wrote":"No, that is still wrong","input":"input-3"},
        {"ref":{"source_id":"s-laptop","chat_id":"billing","message_id":"billing-m4"},
         "agent_said":"Fixed.","person_wrote":"Ship it","input":"input-4"}
    ])
}

/// Chats in the month of the `LeavesChatsOut` modes: the fixture's two and
/// made-up ones.
const MONTH_CHATS: usize = 20;

struct Fixture {
    state: Arc<Dash>,
    address: std::net::SocketAddr,
    _directory: tempfile::TempDir,
    task: tokio::task::JoinHandle<()>,
    model_calls: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<Value>>>,
    runtime: Arc<Mutex<Vec<Value>>>,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What the model writes: the fixture's own writeup, its words only, with
/// its topics' chats as assignments of the numbered chats.
fn draft() -> Value {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    let mut writeup = fixture["result"]["writeup"].clone();
    let assignments: Vec<Value> = fixture["result"]["context"]["chats"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .map(|(index, chat)| {
            let topics = writeup["topics"].as_array().unwrap().iter().enumerate();
            let mut row = vec![json!(index + 1)];
            row.extend(
                topics
                    .filter(|(_, topic)| topic["chats"].as_array().unwrap().contains(&chat["ref"]))
                    .map(|(number, _)| json!(number + 1)),
            );
            Value::Array(row)
        })
        .collect();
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
    for topic in fields["topics"].as_array_mut().unwrap() {
        let topic = topic.as_object_mut().unwrap();
        topic.remove("chats");
        topic.remove("share");
    }
    fields.insert("assignments".into(), Value::Array(assignments));
    // The areas' chats as taggings of the numbered chats.
    let chats = fixture["result"]["context"]["chats"].as_array().unwrap();
    let areas = fields.remove("areas").unwrap();
    let taggings: Vec<Value> = chats
        .iter()
        .enumerate()
        .filter_map(|(index, chat)| {
            let names: Vec<Value> = areas
                .as_array()
                .unwrap()
                .iter()
                .filter(|area| area["chats"].as_array().unwrap().contains(&chat["ref"]))
                .map(|area| area["area"].clone())
                .collect();
            (!names.is_empty()).then(|| {
                let mut row = vec![json!(index + 1)];
                row.extend(names);
                Value::Array(row)
            })
        })
        .collect();
    fields.insert("areas".into(), Value::Array(taggings));
    writeup
}

/// The draft with every chat the model was shown assigned and tagged, the
/// made-up ones to the third topic and to reliability.
fn assigning_all(input: &Value) -> Value {
    let mut draft = draft();
    let listed = input["chats"].as_array().unwrap().len();
    let assignments = draft["assignments"].as_array_mut().unwrap();
    for n in assignments.len() + 1..=listed {
        assignments.push(json!([n, 3]));
    }
    let areas = draft["areas"].as_array_mut().unwrap();
    for n in areas.len() + 1..=listed {
        areas.push(json!([n, "reliability"]));
    }
    draft
}

fn fixture_context() -> mash_app::core::insights::reflection::Context {
    let fixture: Value = serde_json::from_str(FIXTURE).unwrap();
    serde_json::from_value(fixture["result"]["context"].clone()).unwrap()
}

fn completion(content: &str) -> Json<Value> {
    Json(json!({"choices":[{"message":{"content":content},"finish_reason":"stop"}]}))
}

fn written() -> (axum::http::StatusCode, Json<Value>) {
    (
        axum::http::StatusCode::OK,
        completion(&format!("```json\n{}\n```", draft())),
    )
}

fn model(mode: Mode, calls: Arc<AtomicUsize>, asked: Arc<Mutex<Vec<Value>>>) -> Router {
    Router::new().route(
        "/chat/completions",
        post(
            move |headers: axum::http::HeaderMap, Json(body): Json<Value>| async move {
                assert!(headers.contains_key("authorization"));
                let call = calls.fetch_add(1, Ordering::SeqCst);
                let offered = body["tool_choice"] == "auto";
                let input: Value = body["messages"][1]["content"]
                    .as_str()
                    .and_then(|text| serde_json::from_str(text).ok())
                    .unwrap_or_default();
                asked.lock().unwrap().push(body);
                match mode {
                    Mode::LeavesChatsOutOnce if call > 0 => (
                        axum::http::StatusCode::OK,
                        completion(&assigning_all(&input).to_string()),
                    ),
                    Mode::WritesSlowly => {
                        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                        written()
                    }
                    Mode::Looks if offered => (
                        axum::http::StatusCode::OK,
                        Json(json!({"choices":[{"message":{"content":null,"tool_calls":[
                            {"id":format!("a{call}"),"type":"function","function":{"name":"read_chat","arguments":"{}"}},
                            {"id":format!("b{call}"),"type":"function","function":{"name":"search","arguments":"{}"}}
                        ]},"finish_reason":"tool_calls"}]})),
                    ),
                    Mode::Fails => (
                        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({"error": "fixture failure"})),
                    ),
                    Mode::UnsupportedSchema => (
                        axum::http::StatusCode::BAD_REQUEST,
                        Json(json!({"error": "private provider detail"})),
                    ),
                    Mode::RamblesThenWrites if call >= 2 => written(),
                    Mode::Rambles | Mode::RamblesThenWrites | Mode::ScoresThenRambles => (
                        axum::http::StatusCode::OK,
                        completion("What a month you had!"),
                    ),
                    Mode::CutOff => (
                        axum::http::StatusCode::OK,
                        Json(json!({"choices":[{"message":{"content":"","reasoning":"thinking"},"finish_reason":"length"}]})),
                    ),
                    Mode::NoCredits => (
                        axum::http::StatusCode::PAYMENT_REQUIRED,
                        Json(json!({"error":{"message":"account 12345 has no credits"}})),
                    ),
                    Mode::Writes
                    | Mode::Looks
                    | Mode::MisquotesOnce
                    | Mode::Misquotes
                    | Mode::LeavesChatsOutOnce
                    | Mode::LeavesChatsOut
                    | Mode::Judged
                    | Mode::OneNew
                    | Mode::Refuses
                    | Mode::TooManyPrompts
                    | Mode::Scores
                    | Mode::ScoresLost => written(),
                }
            },
        ),
    )
}

/// The service and runtime; the runtime keeps what it saved, so a read after
/// a save finds the month written.
/// The made-up decision service: "No," at the start reads as pushback.
async fn decide(
    mode: Mode,
    headers: axum::http::HeaderMap,
    Json(asked): Json<Value>,
) -> (axum::http::StatusCode, Json<Value>) {
    assert!(headers.contains_key("authorization"));
    let wrote = asked["state"]["person_wrote"].as_str().unwrap();
    let score = if wrote.starts_with("No,") { 0.9 } else { 0.1 };
    if matches!(mode, Mode::Refuses) && score < 0.5 {
        // After the other prompt's answer has arrived.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        return (
            axum::http::StatusCode::PAYMENT_REQUIRED,
            Json(json!({"error": "no credits"})),
        );
    }
    (
        axum::http::StatusCode::OK,
        Json(json!({
            "answers": {"person_pushes_back_on_agent": {"noul": score}},
            "usage": {"input_tokens": 575}
        })),
    )
}

/// The runtime's answer naming the month's prompts still to judge.
fn named(mode: Mode) -> Value {
    let (prompts, candidates, standing) = match mode {
        Mode::Scores | Mode::ScoresThenRambles | Mode::Refuses => (2, candidates(), 0),
        Mode::OneNew => (3, json!([candidates()[0]]), 2),
        Mode::Judged => (1, json!([]), 1),
        Mode::ScoresLost => (0, json!([]), 0),
        _ => (5, json!([]), 0),
    };
    json!({"ok": true, "result": {
        "kind": "reflection_prompts_result", "prompts": prompts,
        "candidates": candidates, "reused": standing, "dropped": 0
    }})
}

fn history(mode: Mode, seen: Arc<Mutex<Vec<Value>>>) -> Router {
    let saved = Arc::new(AtomicBool::new(false));
    let refused = Arc::new(AtomicUsize::new(0));
    // The friction the runtime counts from the scores it keeps.
    let kept: Arc<Mutex<Option<(Value, Value)>>> = Arc::new(Mutex::new(None));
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
        .route("/v1/systemone", post(move |headers, asked| decide(mode, headers, asked)))
        .route("/v1/analytics/runtime", post(move |Json(request): Json<Value>| async move {
            let saving = !request["writeup"].is_null();
            let operation = request["operation"].clone();
            let scored = request.get("pushback").is_some();
            seen.lock().unwrap().push(request);
            if operation == "reflection_prompts" {
                return Json(named(mode));
            }
            let turned_down = match mode {
                Mode::Misquotes => true,
                Mode::MisquotesOnce => saving && refused.fetch_add(1, Ordering::SeqCst) == 0,
                _ => false,
            };
            if saving && turned_down {
                return Json(json!({"ok":false,"error":{"code":"invalid_writeup","message":MISQUOTED}}));
            }
            let mut answer: Value = serde_json::from_str(FIXTURE).unwrap();
            if matches!(mode, Mode::LeavesChatsOutOnce | Mode::LeavesChatsOut) {
                let chats = answer["result"]["context"]["chats"].as_array_mut().unwrap();
                let made_up = chats[1].clone();
                for number in chats.len()..MONTH_CHATS {
                    let mut chat = made_up.clone();
                    chat["ref"]["chat_id"] = json!(format!("made-up-{number}"));
                    chats.push(chat);
                }
            }
            let pushback = seen.lock().unwrap().last().unwrap()["pushback"].clone();
            if matches!(
                mode,
                Mode::Scores
                    | Mode::ScoresThenRambles
                    | Mode::OneNew
                    | Mode::Refuses
                    | Mode::TooManyPrompts
            ) && scored
            {
                let friction = if pushback["skipped"].is_null() {
                    let mut friction = answer["result"]["context"]["friction"].clone();
                    friction["scorer"] = pushback["scorer"].clone();
                    friction["prompts_scored"] = json!(pushback["scores"].as_array().unwrap().len());
                    (friction, Value::Null)
                } else {
                    (Value::Null, json!("too_many_prompts"))
                };
                *kept.lock().unwrap() = Some(friction);
            }
            let held = kept.lock().unwrap().clone();
            if matches!(mode, Mode::Judged) {
                answer["result"]["context"]["friction"]["scorer"] =
                    json!(super::scoring::scorer(&judging()));
            } else if let Some((friction, unmeasured)) = held {
                answer["result"]["context"]["friction"] = friction;
                answer["result"]["context"]["friction_unmeasured"] = unmeasured;
            } else if !scored || matches!(mode, Mode::ScoresLost) {
                answer["result"]["context"]["friction"] = Value::Null;
                answer["result"]["context"]["friction_unmeasured"] = json!("not_scored");
            }
            if saving {
                saved.store(true, Ordering::SeqCst);
            } else if !saved.load(Ordering::SeqCst) {
                answer["result"]["writeup"] = Value::Null;
                answer["result"]["writeup_state"] = json!("none");
            }
            Json(answer)
        }))
}

/// The `[decisions]` table of the modes that configure it.
fn judging() -> mash_app::config::Decisions {
    mash_app::config::Decisions {
        service: mash_app::config::DecisionService::Typesafe,
        model: "jev-latest".into(),
        token_env: "MASH_TEST_API_TOKEN".into(),
        max_prompts_per_month: 1,
    }
}

async fn fixture(mode: Mode, enabled: bool) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let model_calls = Arc::new(AtomicUsize::new(0));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let runtime = Arc::new(Mutex::new(Vec::new()));
    let service =
        model(mode, model_calls.clone(), asked.clone()).merge(history(mode, runtime.clone()));
    let task = tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers]\n[server]\ngroup_id='fixture'\nnode_id='home'\napi_url='http://{address}'\ntoken_env='HOME'\n\
             [assistant]\nbase_url = 'http://{address}'\ntoken_env = 'MASH_TEST_API_TOKEN'\nmodel = 'fixture/chat'\nreflection_model = 'fixture/model'\nenabled = {enabled}\n"
        ),
    )
    .unwrap();
    if matches!(
        mode,
        Mode::Judged
            | Mode::OneNew
            | Mode::Refuses
            | Mode::TooManyPrompts
            | Mode::Scores
            | Mode::ScoresThenRambles
            | Mode::ScoresLost
    ) {
        let bound = if matches!(
            mode,
            Mode::Scores | Mode::ScoresThenRambles | Mode::OneNew | Mode::Refuses
        ) {
            100
        } else {
            1
        };
        let table = format!(
            "\n[decisions]\nservice = 'typesafe'\nmodel = 'jev-latest'\ntoken_env = 'MASH_TEST_API_TOKEN'\nmax_prompts_per_month = {bound}\n"
        );
        let text = std::fs::read_to_string(&config).unwrap() + &table;
        std::fs::write(&config, text).unwrap();
    }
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
        address,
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

fn saves(fixture: &Fixture) -> usize {
    fixture
        .runtime
        .lock()
        .unwrap()
        .iter()
        .filter(|request| !request["writeup"].is_null())
        .count()
}

#[tokio::test]
async fn writing_asks_the_reflection_model_and_saves_the_writeup_as_mashys() {
    let fixture = fixture(Mode::Writes, true).await;
    let path = fixture.state.paths.config.as_ref().unwrap();
    let original = std::fs::read_to_string(path).unwrap();
    std::fs::write(
        path,
        format!("{original}\nreasoning_effort = 'low'\nreflection_max_tokens = 100000\n"),
    )
    .unwrap();
    let reflection = generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap();
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
    assert!(reflection.writeup.is_some());
    let asked = fixture.asked.lock().unwrap()[0].clone();
    assert_eq!(asked["model"], "fixture/model");
    assert_eq!(asked["stream"], false);
    assert_eq!(asked["max_tokens"], 100_000);
    assert_eq!(asked["reasoning_effort"], "low");
    assert_eq!(asked["response_format"]["type"], "json_schema");
    assert_eq!(asked["response_format"]["json_schema"]["strict"], true);
    assert!(asked.get("provider").is_none());
    // Two lookups are offered, and nothing else.
    let tools: Vec<&str> = asked["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(tools, ["read_chat", "search"]);
    let instructions = asked["messages"][0]["content"].as_str().unwrap();
    for rule in [
        "Never score, rank or compare",
        "put each chat in the topic",
        "weak evidence",
        "at least two chats",
        "where it ran, not necessarily what it was about",
        "never mention lookups",
    ] {
        assert!(instructions.contains(rule), "{rule}");
    }
    let input: Value =
        serde_json::from_str(asked["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(input["kind"], "reflection_context");
    // The model is shown the chats numbered, and assigns them by number.
    assert_eq!(input["chats"][0]["n"], 1);
    assert_eq!(input["chats"][1]["n"], 2);
    assert_eq!(draft()["assignments"], json!([[1, 1, 3], [2, 2, 3]]));
    // Read, then saved: Mash, not the reply, says who wrote it and for when.
    let runtime = fixture.runtime.lock().unwrap();
    assert_eq!(runtime.len(), 2);
    let saved = &runtime[1]["writeup"];
    // The assignments are saved as the chats' references.
    let billing = json!({"source_id":"s-laptop","chat_id":"billing"});
    let web = json!({"source_id":"s-desk","chat_id":"web"});
    let chats: Vec<&Value> = saved["topics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|topic| &topic["chats"])
        .collect();
    assert_eq!(
        chats,
        [&json!([billing]), &json!([web]), &json!([billing, web])]
    );
    assert!(saved["assignments"].is_null());
    assert_eq!(
        saved["generated_by"],
        json!({"via":"mashy","agent":null,"model":"fixture/model"})
    );
    assert_eq!(saved["period"]["start"], "2026-11-01T00:00:00-04:00");
    assert_eq!(saved["source_revision"], "revision-1");
    assert!(saved["generated_at"].as_str().unwrap().ends_with('Z'));
}

#[tokio::test]
async fn lookups_stop_at_ten_and_then_the_model_must_write() {
    let fixture = fixture(Mode::Looks, true).await;
    generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap();
    let asked = fixture.asked.lock().unwrap();
    let last = asked.last().unwrap();
    assert_eq!(last["tool_choice"], "none");
    let answered = last["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["role"] == "tool")
        .count();
    assert_eq!(answered, 10);
    // Two lookups a reply: five replies used them up, the sixth wrote.
    assert_eq!(asked.len(), 6);
    assert!(
        asked
            .iter()
            .all(|request| request["response_format"]["json_schema"]["strict"] == true)
    );
    assert!(
        asked[..5]
            .iter()
            .all(|request| request["tool_choice"] == "auto")
    );
}

#[tokio::test]
async fn a_rejected_draft_gets_one_correction_naming_every_field() {
    let fixture = fixture(Mode::MisquotesOnce, true).await;
    let reflection = generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap();
    assert!(reflection.writeup.is_some());
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 2);
    let asked = fixture.asked.lock().unwrap();
    let correction = asked[1]["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(correction["role"], "user");
    let text = correction["content"].as_str().unwrap();
    assert!(text.contains("observations[0].evidence[0]: quote is not in that message"));
    assert!(text.contains("frictions[0].evidence[1]: is not a message of this period"));
    assert_eq!(asked[1]["tool_choice"], "none");
    assert_eq!(asked[0]["response_format"], asked[1]["response_format"]);
}

#[tokio::test]
async fn unsupported_reflection_schema_is_reported_without_fallback_or_retry() {
    let fixture = fixture(Mode::UnsupportedSchema, true).await;
    let error = generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap_err();
    assert!(
        error
            .error
            .message
            .contains("must support strict JSON Schema")
    );
    assert!(!error.error.message.contains("private provider detail"));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
    assert_eq!(saves(&fixture), 0);
}

#[tokio::test]
async fn a_draft_rejected_twice_is_not_saved_or_retried() {
    let fixture = fixture(Mode::Misquotes, true).await;
    let error = generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap_err();
    assert!(
        error
            .error
            .message
            .starts_with("Mashy's reflection did not pass Mash's checks after one correction")
    );
    assert!(error.error.message.contains("frictions[0].evidence[1]"));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 2);
    assert_eq!(saves(&fixture), 2);
    let fixture = self::fixture(Mode::Rambles, true).await;
    assert!(
        generate(&fixture.state, november(), Asked::ByReader)
            .await
            .is_err()
    );
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 2);
    assert_eq!(saves(&fixture), 0);
}

#[tokio::test]
async fn topics_leaving_chats_out_get_one_correction_naming_them() {
    let fixture = fixture(Mode::LeavesChatsOutOnce, true).await;
    let reflection = generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap();
    assert!(reflection.writeup.is_some());
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 2);
    // Turned down by Mash before anything was sent to be saved.
    assert_eq!(saves(&fixture), 1);
    let asked = fixture.asked.lock().unwrap();
    let correction = asked[1]["messages"].as_array().unwrap().last().unwrap();
    let missing: Vec<String> = (3..=MONTH_CHATS).map(|n| n.to_string()).collect();
    assert_eq!(
        correction["content"].as_str().unwrap(),
        format!(
            "Mash rejected these fields. Return the whole corrected JSON object only, with no other text:\n\
             assignments: 18 of the 20 chats are in no topic; assign each to the topic it belongs to: {missing}.\n\
             areas: 18 of the 20 chats have no area; tag each with the area its work attended to: {missing}.",
            missing = missing.join(", ")
        )
    );
    let runtime = fixture.runtime.lock().unwrap();
    let saved = &runtime.last().unwrap()["writeup"];
    assert_eq!(
        saved["topics"][2]["chats"].as_array().unwrap().len(),
        MONTH_CHATS
    );
}

#[tokio::test]
async fn topics_leaving_chats_out_twice_are_not_saved() {
    let fixture = fixture(Mode::LeavesChatsOut, true).await;
    let error = generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap_err();
    let message = &error.error.message;
    assert!(
        message.starts_with("Mashy's reflection did not pass Mash's checks after one correction")
    );
    assert!(message.contains("assignments: 18 of the 20 chats are in no topic"));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 2);
    assert_eq!(saves(&fixture), 0);
}

#[test]
fn assignments_name_only_numbered_chats_and_written_topics() {
    let context = fixture_context();
    let with = |assignments: Value| {
        let mut reply = draft();
        reply["assignments"] = assignments;
        reply::read(&reply.to_string()).unwrap().into_writeup(
            &context,
            "fixture/model",
            "2026-12-02T10:00:00Z",
        )
    };
    assert!(with(json!([[1, 1, 3], [2, 2, 3]])).is_ok());
    // The same chat may be named in two items, in at most two topics.
    assert!(with(json!([[1, 1], [1, 3], [2, 2, 3]])).is_ok());
    let problems = with(json!([
        [1, 1, 3],
        [2, 2, 3],
        [99, 1],
        [1, 9],
        [2, 1],
        [],
        [1]
    ]))
    .unwrap_err();
    assert_eq!(
        problems,
        "assignments[2]: 99 is not the n of a chats[] item.\n\
         assignments[3]: topic 9 is not one of the 3 topics, numbered from 1.\n\
         assignments[4]: chat 2 is in more than two topics.\n\
         assignments[5]: must be [n, topic] or [n, topic, topic].\n\
         assignments[6]: must be [n, topic] or [n, topic, topic]."
    );
    // A topic no chat is in is named too; one chat of two may be left out.
    let problems = with(json!([[1, 1]])).unwrap_err();
    assert_eq!(
        problems,
        "topics[1]: no chat is assigned to it.\ntopics[2]: no chat is assigned to it."
    );
    let mut copied = draft();
    copied["topics"][0]["chats"] = json!([]);
    assert!(reply::read(&copied.to_string()).is_err());
}

#[tokio::test]
async fn a_failed_cut_off_or_unpaid_request_is_named_and_not_retried() {
    for (mode, words) in [
        (Mode::Fails, "refused the request"),
        (Mode::CutOff, "ran out of room before finishing"),
        (Mode::NoCredits, "needs more credits"),
    ] {
        let fixture = fixture(mode, true).await;
        let error = generate(&fixture.state, november(), Asked::ByReader)
            .await
            .unwrap_err();
        assert!(
            error.error.message.contains(words),
            "{}",
            error.error.message
        );
        assert!(!error.error.message.contains("12345"));
        assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
        assert_eq!(saves(&fixture), 0);
    }
}

fn operations(fixture: &Fixture) -> Vec<(String, bool)> {
    fixture
        .runtime
        .lock()
        .unwrap()
        .iter()
        .map(|request| {
            (
                request["operation"].as_str().unwrap_or_default().to_owned(),
                request.get("pushback").is_some(),
            )
        })
        .collect()
}

#[tokio::test]
async fn without_decisions_no_prompts_are_read_or_scored() {
    let fixture = fixture(Mode::Writes, true).await;
    let reflection = generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap();
    assert!(reflection.writeup.is_some());
    assert!(
        operations(&fixture)
            .iter()
            .all(|(operation, scored)| operation == "reflection" && !scored)
    );
    // Mashy is told friction was not counted.
    let asked = fixture.asked.lock().unwrap()[0].to_string();
    assert!(asked.contains("When friction is null, nothing was counted"));
    assert!(asked.contains(r#"\"friction_unmeasured\":\"not_scored\""#));
}

#[tokio::test]
async fn a_month_whose_prompts_all_have_kept_scores_sends_the_decision_service_nothing() {
    let fixture = fixture(Mode::Judged, true).await;
    // No decision service is reachable in this test: asking it would fail.
    generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap();
    let operations = operations(&fixture);
    assert!(operations.iter().all(|(_, scored)| !scored));
    let runtime = fixture.runtime.lock().unwrap().clone();
    let asked: Vec<_> = runtime
        .iter()
        .filter(|request| request["operation"] == "reflection_prompts")
        .collect();
    assert_eq!(asked.len(), 1);
    // The runtime is told the scorer, to leave out what it already judged.
    assert_eq!(asked[0]["scorer"], super::scoring::scorer(&judging()));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn writing_again_sends_only_the_prompt_without_a_kept_score() {
    let fixture = fixture(Mode::OneNew, true).await;
    let endpoint = format!("http://{}/v1/systemone", fixture.address);
    let reflection = super::decisions::TEST_ENDPOINT
        .scope(
            endpoint,
            generate(&fixture.state, november(), Asked::ByReader),
        )
        .await
        .unwrap();
    assert!(reflection.writeup.is_some());
    let runtime = fixture.runtime.lock().unwrap().clone();
    let request = runtime
        .iter()
        .find(|request| request.get("pushback").is_some())
        .unwrap();
    // One score for the one prompt named, with what was read to give it;
    // the runtime joins it to the two it kept.
    assert_eq!(
        request["pushback"]["scores"],
        json!([{
            "ref": {"source_id":"s-laptop","chat_id":"billing","message_id":"billing-m3"},
            "score": 0.9,
            "input": "input-3"
        }])
    );
    assert_eq!(request["pushback"]["input_tokens"], 575);
}

#[tokio::test]
async fn a_refusal_part_way_keeps_the_scores_that_arrived_and_writes_nothing() {
    let fixture = fixture(Mode::Refuses, true).await;
    let endpoint = format!("http://{}/v1/systemone", fixture.address);
    let error = super::decisions::TEST_ENDPOINT
        .scope(
            endpoint,
            generate(&fixture.state, november(), Asked::ByReader),
        )
        .await
        .unwrap_err();
    assert!(error.error.message.contains("needs more credits"));
    assert!(error.error.message.contains("sends only the rest"));
    let runtime = fixture.runtime.lock().unwrap().clone();
    let kept: Vec<_> = runtime
        .iter()
        .filter(|request| request.get("pushback").is_some())
        .collect();
    assert_eq!(kept.len(), 1);
    let scores = kept[0]["pushback"]["scores"].as_array().unwrap();
    assert_eq!(scores.len(), 1);
    assert_eq!(scores[0]["ref"]["message_id"], "billing-m3");
    // Mashy was not asked, nothing was saved, and nothing was asked twice.
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 0);
    assert_eq!(saves(&fixture), 0);
}

#[tokio::test]
async fn a_month_over_the_bound_is_written_unscored_and_sends_nothing() {
    let fixture = fixture(Mode::TooManyPrompts, true).await;
    generate(&fixture.state, november(), Asked::ByReader)
        .await
        .unwrap();
    let runtime = fixture.runtime.lock().unwrap().clone();
    let asked: Vec<_> = runtime
        .iter()
        .map(|request| request["operation"].clone())
        .collect();
    assert_eq!(asked[1], "reflection_prompts");
    assert_eq!(runtime[1]["limit"], 1);
    let scored = runtime
        .iter()
        .find(|request| request.get("pushback").is_some())
        .unwrap();
    assert_eq!(scored["pushback"]["skipped"], "too_many_prompts");
    assert_eq!(scored["pushback"]["scores"], json!([]));
    assert_eq!(scored["pushback"]["input_tokens"], 0);
}

#[tokio::test]
async fn writing_needs_mashy_on_and_asks_nothing_otherwise() {
    let fixture = fixture(Mode::Writes, false).await;
    let error = writing::start(fixture.state.clone(), november(), Asked::ByReader)
        .await
        .unwrap_err();
    assert!(error.error.message.contains("Enable Mashy"));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 0);
    assert!(fixture.runtime.lock().unwrap().is_empty());
}

/// Wait until the month's writing has ended, and say how.
async fn ended(fixture: &Fixture) -> Option<writing::Writing> {
    for _ in 0..200 {
        match fixture.state.reflections.of(&november()) {
            Some(writing::Writing::Writing { .. }) => {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            other => return other,
        }
    }
    panic!("the writing did not end");
}

#[tokio::test]
async fn a_month_is_written_once_at_a_time_and_its_failure_is_kept() {
    let fixture = fixture(Mode::WritesSlowly, true).await;
    let state = fixture.state.clone();
    let (first, second) = tokio::join!(
        writing::start(state.clone(), november(), Asked::ByReader),
        writing::start(state.clone(), november(), Asked::ByReader),
    );
    assert!(matches!(first.unwrap(), writing::Writing::Writing { .. }));
    assert!(matches!(second.unwrap(), writing::Writing::Writing { .. }));
    assert_eq!(ended(&fixture).await, None);
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
    // Written: asking again finds it current and does not ask the model.
    writing::start(state, november(), Asked::ByReader)
        .await
        .unwrap();
    assert_eq!(ended(&fixture).await, None);
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);

    let failing = self::fixture(Mode::Fails, true).await;
    writing::start(failing.state.clone(), november(), Asked::ByReader)
        .await
        .unwrap();
    let Some(writing::Writing::Failed { reason, .. }) = ended(&failing).await else {
        panic!("the failure was not kept");
    };
    assert!(reason.contains("refused the request"));
    // Kept until the reader asks again, which is one new attempt.
    assert_eq!(failing.model_calls.load(Ordering::SeqCst), 1);
    writing::start(failing.state.clone(), november(), Asked::ByReader)
        .await
        .unwrap();
    assert!(ended(&failing).await.is_some());
    assert_eq!(failing.model_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_period_that_is_not_one_is_refused_before_anything_runs() {
    let fixture = fixture(Mode::Writes, true).await;
    for (start, end, tz) in [
        ("yesterday", "2026-12-01T00:00:00Z", "UTC"),
        ("2026-12-01T00:00:00Z", "2026-11-01T00:00:00Z", "UTC"),
        ("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z", "../etc"),
        ("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z", "UTC; rm"),
    ] {
        let period = Period {
            start: start.into(),
            end: end.into(),
            tz: tz.into(),
        };
        assert!(
            writing::start(fixture.state.clone(), period, Asked::ByReader)
                .await
                .is_err()
        );
    }
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_reply_is_read_only_as_a_reflection_draft() {
    assert!(reply::read(&draft().to_string()).is_ok());
    for reply in [
        "not JSON".to_owned(),
        "{}".to_owned(),
        json!({"headline": "Only a headline"}).to_string(),
    ] {
        assert!(reply::read(&reply).is_err());
    }
    // Inside the sections every field is the saved writeup's: an extra one is
    // refused, and the correction names where it is.
    let mut extra = draft();
    extra["topics"][0]["mood"] = json!("great");
    let problem = unread(&extra.to_string());
    assert!(
        problem.starts_with("topics[0].mood: unknown field `mood`"),
        "{}",
        problem
    );
    // A missing field and a wrong type are named the same way, without the
    // reply's own words.
    let mut missing = draft();
    missing.as_object_mut().unwrap().remove("frictions");
    assert_eq!(
        unread(&missing.to_string()),
        "reply: missing field `frictions`"
    );
    let mut wrong = draft();
    wrong["observations"] = json!("private words");
    let problem = unread(&wrong.to_string());
    assert_eq!(
        problem,
        "observations: invalid type: a string, expected a sequence"
    );
    assert_eq!(
        unread(""),
        "reply: was empty; return the reflection as one JSON object."
    );
}

#[test]
fn a_draft_is_read_inside_a_fence_or_words_and_beside_unknown_top_level_keys() {
    let body = draft().to_string();
    for reply in [
        format!("```json\n{body}\n```"),
        format!("```\n{body}\n```"),
        format!("Here is the reflection:\n```json\n{body}\n```\nI hope it helps."),
        format!("Here is the reflection: {body}"),
        format!("{body}\n"),
    ] {
        assert!(reply::read(&reply).is_ok(), "{reply}");
    }
    let mut extra = draft();
    extra["notes"] = json!("written carefully");
    extra["format_version"] = json!(2);
    assert!(reply::read(&extra.to_string()).is_ok());
    // Two objects are not one draft.
    assert!(reply::read(&format!("{body} {body}")).is_err());
}

#[tokio::test]
async fn an_automatic_writing_gets_one_fresh_conversation_after_a_reply_that_is_no_draft() {
    // Asked for by the page, a draft and its correction that are not
    // reflections get one fresh conversation, which writes.
    let fixture = fixture(Mode::RamblesThenWrites, true).await;
    let reflection = generate(&fixture.state, november(), Asked::Automatically)
        .await
        .unwrap();
    assert!(reflection.writeup.is_some());
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 3);
    // The fresh conversation starts over: the instructions and the context.
    assert_eq!(
        fixture.asked.lock().unwrap()[2]["messages"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Only one: a second failure ends the writing.
    let fixture = self::fixture(Mode::Rambles, true).await;
    let error = generate(&fixture.state, november(), Asked::Automatically)
        .await
        .unwrap_err();
    assert!(error.error.message.contains("reply: holds no JSON object"));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 4);
    assert_eq!(saves(&fixture), 0);
    // Asked for by the reader, it is never retried.
    let fixture = self::fixture(Mode::RamblesThenWrites, true).await;
    assert!(
        generate(&fixture.state, november(), Asked::ByReader)
            .await
            .is_err()
    );
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 2);
    // Nor is a draft that read but failed Mash's checks.
    let fixture = self::fixture(Mode::Misquotes, true).await;
    assert!(
        generate(&fixture.state, november(), Asked::Automatically)
            .await
            .is_err()
    );
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_fresh_conversation_never_scores_friction_again() {
    let fixture = fixture(Mode::ScoresThenRambles, true).await;
    let endpoint = format!("http://{}/v1/systemone", fixture.address);
    let written = super::decisions::TEST_ENDPOINT
        .scope(
            endpoint,
            generate(&fixture.state, november(), Asked::Automatically),
        )
        .await;
    assert!(written.is_err());
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 4);
    let operations = operations(&fixture);
    let prompts = operations
        .iter()
        .filter(|(operation, _)| operation == "reflection_prompts")
        .count();
    let scored = operations.iter().filter(|(_, scored)| *scored).count();
    assert_eq!((prompts, scored), (1, 1));
}

#[tokio::test]
async fn writing_beyond_loopback_needs_sign_in_and_an_allowed_origin_but_no_services() {
    let mut fixture = fixture(Mode::Writes, true).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = "0123456789abcdef0123456789abcdef";
    let state = Arc::get_mut(&mut fixture.state).unwrap();
    state.hosts = crate::allowed_hosts(address);
    state.loopback = false;
    state.access = crate::access::Access::new(Some(token));
    assert!(!state.services.managed());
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
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 0);
    assert!(fixture.runtime.lock().unwrap().is_empty());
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
    // Signed in on an allowed origin, without a services configuration, it
    // is written: a derived cache, not a settings change.
    let started = send(body).await.unwrap();
    assert_eq!(started.status(), reqwest::StatusCode::OK);
    let answer: Value = started.json().await.unwrap();
    assert_eq!(answer["state"], "writing");
    assert_eq!(ended(&fixture).await, None);
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 1);
    // The read says how the writing stands beside the reflection.
    let read = client
        .get(format!(
            "http://{address}/api/insights/reflection?start=2026-11-01T00:00:00-04:00&end=2026-12-01T00:00:00-05:00&tz=America/New_York"
        ))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    let page: Value = read.json().await.unwrap();
    assert_eq!(page["writeup_state"], "current");
    assert_eq!(page["writing"], Value::Null);
    task.abort();
}

#[test]
fn mashy_tells_times_in_the_months_zone_not_the_offset_the_start_is_written_with() {
    let period = |start: &str, tz: &str| Period {
        start: start.into(),
        end: "2026-12-01T00:00:00Z".into(),
        tz: tz.into(),
    };
    let start: jiff::Timestamp = "2026-10-31T17:00:00Z".parse().unwrap();
    let home = period("2026-10-31T17:00:00.000Z", "Asia/Ho_Chi_Minh");
    assert_eq!(super::zone_offset(&home, start), 7 * 60);
    let unknown = period("2026-11-01T00:00:00+07:00", "Mars/Olympus_Mons");
    assert_eq!(super::zone_offset(&unknown, start), 7 * 60);
}

#[test]
fn areas_are_tagged_by_number_and_named_problems_refused() {
    use super::areas;
    let context = fixture_context();
    let tagged = areas::areas(
        &[
            json!([1, "testing", "ui_ux"]).as_array().unwrap().clone(),
            json!([2, "testing"]).as_array().unwrap().clone(),
        ],
        &context,
    )
    .unwrap();
    let names: Vec<_> = tagged
        .iter()
        .map(|area| (serde_json::to_value(area.area).unwrap(), area.chats.len()))
        .collect();
    assert_eq!(names, [(json!("ui_ux"), 1), (json!("testing"), 2)]);
    let problems = areas::areas(
        &[
            json!([1, "vibes"]).as_array().unwrap().clone(),
            json!([9, "docs"]).as_array().unwrap().clone(),
            json!([2]).as_array().unwrap().clone(),
        ],
        &context,
    )
    .unwrap_err();
    assert_eq!(
        problems,
        [
            "areas[0]: \"vibes\" is not one of the areas.",
            "areas[1]: 9 is not the n of a chats[] item.",
            "areas[2]: must be [n, area] or [n, area, area].",
            "areas: 2 of the 2 chats have no area; tag each with the area its work attended to: 1, 2.",
        ]
    );
    // Like topics, areas hold nearly every chat: of two, one may go untagged.
    let one = [json!([2, "docs"]).as_array().unwrap().clone()];
    assert!(areas::areas(&one, &context).is_ok());
    assert!(areas::areas(&[], &context).is_err());
    assert_eq!(
        (
            areas::allowance(2),
            areas::allowance(20),
            areas::allowance(98)
        ),
        (1, 4, 19)
    );
}

#[test]
fn an_automation_takes_its_counts_from_its_repeat() {
    use super::areas::{self, Proposed};
    let mut context = fixture_context();
    context.similar_instructions.push(
        serde_json::from_value(json!({
            "text": "count the lines of code", "variants": 2, "chats": 3, "times": 5,
            "messages": []
        }))
        .unwrap(),
    );
    let proposed = |kind: &str| -> Proposed {
        serde_json::from_value(json!({
            "based_on": {"kind": kind, "n": 1},
            "instruction": "Count lines of code",
            "times": 99,
            "evidence": [],
            "automation": {"kind": "script", "title": "A count script", "detail": "d", "draft": "tokei"}
        }))
        .unwrap()
    };
    let [counted] = areas::automations(vec![proposed("similar")], &context)
        .unwrap()
        .try_into()
        .unwrap();
    assert_eq!((counted.times, counted.chats), (5, 3));
    assert_eq!(
        areas::automations(vec![proposed("instruction")], &context).unwrap_err(),
        ["automations[0].based_on: is not the n of a repeated_instructions item."]
    );
}

#[test]
fn the_model_reads_numbered_repeats_and_the_mash_skills() {
    let mut context = fixture_context();
    context.similar_instructions.push(
        serde_json::from_value(json!({
            "text": "count the lines of code", "variants": 2, "chats": 3, "times": 5,
            "messages": []
        }))
        .unwrap(),
    );
    let input: Value = serde_json::from_str(&super::topics::numbered(&context).unwrap()).unwrap();
    assert_eq!(input["similar_instructions"][0]["n"], 1);
    assert_eq!(input["chats"][1]["n"], 2);
    let skills = input["mash_skills"].as_array().unwrap();
    assert!(skills.iter().any(|skill| skill["name"] == "/mash:handoff"));
    assert!(
        skills
            .iter()
            .all(|skill| skill["description"].as_str().unwrap().len() <= 200)
    );
}

#[tokio::test]
async fn scored_friction_reaches_mashy_the_saved_writeup_and_later_reads() {
    let fixture = fixture(Mode::Scores, true).await;
    let endpoint = format!("http://{}/v1/systemone", fixture.address);
    let reflection = super::decisions::TEST_ENDPOINT
        .scope(
            endpoint,
            generate(&fixture.state, november(), Asked::ByReader),
        )
        .await
        .unwrap();
    let judge = super::scoring::scorer(&judging());
    let kept = |context: &mash_app::core::insights::reflection::Context| {
        context
            .friction
            .as_ref()
            .map(|friction| (friction.scorer.clone(), friction.prompts_scored))
    };
    assert!(reflection.writeup.is_some());
    assert_eq!(kept(&reflection.context), Some((judge.clone(), 2)));
    let runtime = fixture.runtime.lock().unwrap().clone();
    let request = runtime
        .iter()
        .find(|request| request.get("pushback").is_some())
        .unwrap();
    let values: Vec<f64> = request["pushback"]["scores"]
        .as_array()
        .unwrap()
        .iter()
        .map(|score| score["score"].as_f64().unwrap())
        .collect();
    assert_eq!(values.len(), 2);
    assert!(values.contains(&0.9) && values.contains(&0.1));
    assert_eq!(request["pushback"]["input_tokens"], 1150);
    // Mashy is given the counts, and the page reads them after the save.
    let asked = fixture.asked.lock().unwrap()[0].to_string();
    assert!(asked.contains(&judge));
    let page = super::read(&fixture.state, november()).await.unwrap();
    assert_eq!(kept(&page.context), Some((judge, 2)));
    assert_eq!(saves(&fixture), 1);
}

#[tokio::test]
async fn scores_the_runtime_did_not_keep_fail_the_writing_with_its_reason() {
    let fixture = fixture(Mode::ScoresLost, true).await;
    writing::start(fixture.state.clone(), november(), Asked::ByReader)
        .await
        .unwrap();
    let Some(writing::Writing::Failed { reason, .. }) = ended(&fixture).await else {
        panic!("the writing did not fail");
    };
    assert!(reason.contains("did not keep the decision service's friction scores"));
    assert_eq!(fixture.model_calls.load(Ordering::SeqCst), 0);
    assert_eq!(saves(&fixture), 0);
}

/// What is wrong with a reply that is not a draft.
fn unread(reply: &str) -> String {
    match reply::read(reply) {
        Ok(_) => panic!("the reply was read as a draft"),
        Err(unread) => unread.problem,
    }
}

/// The writing-status route's answer for `period`, read from memory only.
async fn writing_status(state: &Arc<Dash>, period: Period) -> (axum::http::StatusCode, Value) {
    use axum::extract::{Query, State};
    let response = super::writing_route(State(state.clone()), Ok(Query(period))).await;
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn the_writing_status_says_how_writing_stands_without_reading_history() {
    let fixture = fixture(Mode::WritesSlowly, true).await;
    let (status, answer) = writing_status(&fixture.state, november()).await;
    assert_eq!(status, axum::http::StatusCode::OK);
    assert_eq!(answer, json!({"writing": null}));
    writing::start(fixture.state.clone(), november(), Asked::ByReader)
        .await
        .unwrap();
    let (_, answer) = writing_status(&fixture.state, november()).await;
    assert_eq!(answer["writing"]["state"], "writing");
    let reads = fixture.runtime.lock().unwrap().len();
    writing_status(&fixture.state, november()).await;
    assert_eq!(fixture.runtime.lock().unwrap().len(), reads);
    assert_eq!(ended(&fixture).await, None);
    let (_, answer) = writing_status(&fixture.state, november()).await;
    assert_eq!(answer, json!({"writing": null}));

    let failing = self::fixture(Mode::Fails, true).await;
    writing::start(failing.state.clone(), november(), Asked::ByReader)
        .await
        .unwrap();
    assert!(ended(&failing).await.is_some());
    let (_, answer) = writing_status(&failing.state, november()).await;
    assert_eq!(answer["writing"]["state"], "failed");

    let mut backwards = november();
    std::mem::swap(&mut backwards.start, &mut backwards.end);
    let (status, _) = writing_status(&fixture.state, backwards).await;
    assert_eq!(status, axum::http::StatusCode::BAD_REQUEST);
}

#[test]
fn a_draft_keeps_listed_icons_and_names_every_unlisted_one() {
    let context = fixture_context();
    let mut draft = draft();
    draft["topics"][0]["icon"] = json!("rocket");
    draft["frictions"][0]["fix"]["icon"] = json!("wrench");
    draft["questions"][0]["icon"] = json!("question");
    draft["time_pattern"] = json!("Most chats began after 22:00.");
    draft["time_pattern_icon"] = json!("moon");
    let read = super::reply::read(&draft.to_string()).unwrap();
    let writeup = read
        .into_writeup(&context, "model", "2026-12-01T00:00:00Z")
        .unwrap();
    let saved = serde_json::to_value(&writeup).unwrap();
    assert_eq!(saved["topics"][0]["icon"], "rocket");
    assert_eq!(saved["frictions"][0]["fix"]["icon"], "wrench");
    assert_eq!(saved["time_pattern_icon"], "moon");
    // An item Mashy gave no icon stays without one, and is drawn by fallback.
    assert!(saved["topics"][1].get("icon").is_none());
    assert!(saved["observations"][0].get("icon").is_none());

    draft["topics"][1]["icon"] = json!("sparkle");
    draft["frictions"][0]["icon"] = json!("fire");
    draft["time_pattern_icon"] = json!("sunrise");
    let read = super::reply::read(&draft.to_string()).unwrap();
    let problems = read
        .into_writeup(&context, "model", "2026-12-01T00:00:00Z")
        .unwrap_err();
    let fields: Vec<&str> = problems
        .lines()
        .map(|line| line.split_once(": ").unwrap().0)
        .collect();
    assert_eq!(
        fields,
        ["topics[1].icon", "frictions[0].icon", "time_pattern_icon"]
    );
    assert!(problems.contains("use one of: database, hard-drives"));
    assert!(super::model::instructions().contains("magnifying-glass, funnel"));
    assert!(!super::model::instructions().contains("{ICONS}"));
}

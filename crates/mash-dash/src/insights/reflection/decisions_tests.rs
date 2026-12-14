//! Score persistence and reuse, independently of prose generation.
use super::{TEST_ENDPOINT, judge};
use crate::insights::reflection::section::tests::{Mode, fixture, page};
use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use mash_app::{config::Decisions, core::insights::reflection};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
enum Case {
    Reused,
    NewPrompt,
    Refuses,
    OverBound,
    Scores,
    Lost,
}

#[derive(Clone)]
struct Server {
    case: Case,
    requests: Arc<Mutex<Vec<Value>>>,
}

fn decisions() -> Decisions {
    serde_json::from_value(json!({"service":"typesafe","model":"jev-latest","token_env":"MASH_TEST_API_TOKEN","max_prompts_per_month":100})).unwrap()
}

async fn runtime(State(server): State<Server>, Json(request): Json<Value>) -> Json<Value> {
    server.requests.lock().unwrap().push(request.clone());
    if request["operation"] == "reflection_prompts" {
        let count = match server.case {
            Case::Reused | Case::OverBound | Case::Lost => 0,
            Case::NewPrompt => 1,
            _ => 2,
        };
        let candidates: Vec<_> = (0..count).map(|n| json!({
            "ref":{"source_id":"s-laptop","chat_id":"billing","message_id":format!("billing-m{n}")},
            "agent_said":"Done.","person_wrote":if n == 0 {"No, fix it"} else {"Ship it"},"input":format!("input-{n}")
        })).collect();
        return Json(
            json!({"ok":true,"result":{"kind":"reflection_prompts_result","prompts":if matches!(server.case, Case::OverBound) {101} else {2},"candidates":candidates,"reused":if matches!(server.case, Case::Reused) {2} else {0},"dropped":0}}),
        );
    }
    let mut context = page().data.context;
    context.source_revision = "snapshot".into();
    if matches!(server.case, Case::Lost) {
        context.friction = None;
        context.friction_unmeasured = Some(reflection::FrictionUnmeasured::NotScored);
    } else if matches!(server.case, Case::OverBound) {
        context.friction = None;
        context.friction_unmeasured = Some(reflection::FrictionUnmeasured::TooManyPrompts);
    } else {
        let facts = context.friction.as_mut().unwrap();
        facts.scorer = request["pushback"]["scorer"].as_str().unwrap().into();
        facts.prompts_scored = request["pushback"]["scores"].as_array().unwrap().len() as u64;
        context.friction_unmeasured = None;
    }
    Json(
        json!({"ok":true,"result":{"kind":"reflection_result","context":context,"writeup":null,"writeup_state":"none"}}),
    )
}

async fn decide(
    State(server): State<Server>,
    Json(request): Json<Value>,
) -> (StatusCode, Json<Value>) {
    server.requests.lock().unwrap().push(request.clone());
    let score = if request["state"]["person_wrote"] == "No, fix it" {
        0.9
    } else {
        0.1
    };
    if matches!(server.case, Case::Refuses) && score < 0.5 {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        return (StatusCode::PAYMENT_REQUIRED, Json(json!({})));
    }
    (
        StatusCode::OK,
        Json(
            json!({"answers":{"person_pushes_back_on_agent":{"noul":score}},"usage":{"input_tokens":575}}),
        ),
    )
}

struct Outcome {
    result: Result<reflection::Context, crate::AppError>,
    requests: Vec<Value>,
}

async fn run(case: Case) -> Outcome {
    let fixture = fixture(Mode::Writes).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = Server {
        case,
        requests: Arc::default(),
    };
    let routes = Router::new()
        .route("/v1/analytics/runtime", post(runtime))
        .route("/v1/analytics/source", post(|| async {Json(json!({"format_version":1,"source_revision":"snapshot","sources":[],"chats":[],"messages":[],"turns":[],"memories":[],"evidence":[]}))}))
        .route("/v1/analytics/query", post(|| async {Json(json!({"columns":[],"rows":[],"truncated":false,"warnings":[],"provenance":{"source_revision":"snapshot","sources":[],"sql":"","parameters":{},"executed_at":"now","scope":null,"excluded_undated_messages":0}}))}))
        .route("/decide", post(decide)).with_state(server.clone());
    let task = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    let path = fixture.dash.paths.config.as_ref().unwrap();
    let config = std::fs::read_to_string(path).unwrap();
    let config = config
        .lines()
        .map(|line| {
            if line.starts_with("api_url=") {
                format!("api_url='http://{address}'")
            } else {
                line.into()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(path, config).unwrap();
    let mut context = page().data.context;
    context.friction.as_mut().unwrap().scorer = super::scorer(&decisions());
    if !matches!(case, Case::Reused) {
        context.friction = None;
    }
    let result = TEST_ENDPOINT
        .scope(
            format!("http://{address}/decide"),
            judge(
                &fixture.dash,
                context.period.clone(),
                &decisions(),
                context,
                None,
            ),
        )
        .await;
    task.abort();
    let requests = server.requests.lock().unwrap().clone();
    assert!(
        fixture.server.requests.lock().unwrap().is_empty(),
        "scoring never invokes prose generation"
    );
    Outcome { result, requests }
}

#[tokio::test]
async fn kept_scores_need_no_paid_requests_or_save() {
    let outcome = run(Case::Reused).await;
    outcome.result.unwrap();
    assert_eq!(outcome.requests.len(), 1);
    assert_eq!(outcome.requests[0]["scorer"], super::scorer(&decisions()));
}

#[tokio::test]
async fn only_unscored_candidates_are_sent_and_kept_with_input_and_usage() {
    for (case, count) in [(Case::NewPrompt, 1), (Case::Scores, 2)] {
        let outcome = run(case).await;
        assert_eq!(
            outcome.result.unwrap().friction.unwrap().prompts_scored,
            count
        );
        let saved = outcome
            .requests
            .iter()
            .find(|r| r.get("pushback").is_some())
            .unwrap();
        assert_eq!(
            saved["pushback"]["scores"].as_array().unwrap().len() as u64,
            count
        );
        assert_eq!(saved["pushback"]["input_tokens"], 575 * count);
        assert!(
            saved["pushback"]["scores"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s["input"].as_str().unwrap().starts_with("input-"))
        );
    }
}

#[tokio::test]
async fn partial_refusal_keeps_received_scores_before_failing() {
    let outcome = run(Case::Refuses).await;
    assert!(
        outcome
            .result
            .unwrap_err()
            .error
            .message
            .contains("needs more credits")
    );
    let saves: Vec<_> = outcome
        .requests
        .iter()
        .filter(|r| r.get("pushback").is_some())
        .collect();
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0]["pushback"]["scores"].as_array().unwrap().len(), 1);
    assert_eq!(saves[0]["pushback"]["scores"][0]["score"], 0.9);
    assert_eq!(
        outcome
            .requests
            .iter()
            .filter(|r| r.get("state").is_some())
            .count(),
        2
    );
}

#[tokio::test]
async fn over_bound_is_explicitly_unmeasured_and_lost_scores_fail() {
    let outcome = run(Case::OverBound).await;
    assert_eq!(
        outcome.result.unwrap().friction_unmeasured,
        Some(reflection::FrictionUnmeasured::TooManyPrompts)
    );
    assert!(outcome.requests.iter().all(|r| r.get("state").is_none()));
    let saved = outcome
        .requests
        .iter()
        .find(|r| r.get("pushback").is_some())
        .unwrap();
    assert_eq!(saved["pushback"]["skipped"], "too_many_prompts");
    assert_eq!(saved["pushback"]["input_tokens"], 0);
    assert!(
        run(Case::Lost)
            .await
            .result
            .unwrap_err()
            .error
            .message
            .contains("did not keep")
    );
}

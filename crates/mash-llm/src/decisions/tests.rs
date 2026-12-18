//! The decision service's requests, against a local test endpoint.
use super::{CONCURRENCY, Refusal, THRESHOLD, score, score_missing, scorer};
use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
use mash_protocol::insights::reflection::{
    CandidatePrompt, Candidates, MessageRef, PromptsKind, Skipped,
};
use mash_search::config::{DecisionService, Decisions};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Each request's authorization header and body.
type Asked = Arc<Mutex<Vec<(Option<String>, Value)>>>;

#[derive(Clone, Default)]
struct Service {
    asked: Asked,
    running: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
    /// Answer every request with this status instead of a decision.
    status: Option<u16>,
    /// Answer with `status` only from this request on, counting from zero.
    refuse_from: usize,
    /// Wait this long before answering.
    pause: Duration,
}

async fn decide(
    State(service): State<Service>,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    let now = service.running.fetch_add(1, Ordering::SeqCst) + 1;
    service.most.fetch_max(now, Ordering::SeqCst);
    let key = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let position = {
        let mut asked = service.asked.lock().unwrap();
        asked.push((key, body.clone()));
        asked.len() - 1
    };
    tokio::time::sleep(service.pause).await;
    service.running.fetch_sub(1, Ordering::SeqCst);
    if let Some(code) = service.status
        && position >= service.refuse_from
    {
        return (
            StatusCode::from_u16(code).unwrap(),
            Json(json!({"error": "no"})),
        );
    }
    // "No," at the start reads as pushback; anything else does not.
    let wrote = body["state"]["person_wrote"].as_str().unwrap_or_default();
    let noul = if wrote.starts_with("No,") { 0.9 } else { 0.1 };
    (
        StatusCode::OK,
        Json(json!({
            "model": "jev-latest",
            "answers": {"person_pushes_back_on_agent": {"noul": noul}},
            "usage": {"input_tokens": 575, "output_tokens": 3}
        })),
    )
}

async fn serve(service: Service) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = Router::new()
        .route("/v1/systemone", post(decide))
        .with_state(service);
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{address}/v1/systemone"), task)
}

fn decisions() -> Decisions {
    Decisions {
        service: DecisionService::Typesafe,
        model: "jev-latest".into(),
        token_env: "MASH_TEST_DECISIONS_KEY".into(),
        max_prompts_per_month: 6_000,
    }
}

fn candidate(number: usize, wrote: &str) -> CandidatePrompt {
    CandidatePrompt {
        reference: MessageRef {
            source_id: "s-laptop".into(),
            chat_id: "billing".into(),
            message_id: format!("m{number}"),
        },
        agent_said: "Done: the tests pass.".into(),
        person_wrote: wrote.into(),
        input: Some(format!("input-{number}")),
    }
}

fn month(count: usize) -> Vec<CandidatePrompt> {
    (0..count)
        .map(|number| {
            candidate(
                number,
                if number % 3 == 0 {
                    "No, the other file"
                } else {
                    "Now ship it"
                },
            )
        })
        .collect()
}

#[tokio::test]
async fn each_prompt_is_asked_once_with_the_question_and_at_most_four_at_once() {
    let service = Service {
        pause: Duration::from_millis(20),
        ..Service::default()
    };
    let (endpoint, task) = serve(service.clone()).await;
    let scored = score(
        &endpoint,
        "secret-key",
        &decisions(),
        month(12),
        Duration::from_secs(5),
    )
    .await;
    task.abort();
    assert_eq!(scored.stopped, None);
    let scored = scored.pushback;
    assert_eq!(scored.scores.len(), 12);
    // Each score names what was read, as its candidate did.
    assert!(scored.scores.iter().all(|score| {
        score.input.as_deref() == Some(&format!("input-{}", &score.reference.message_id[1..]))
    }));
    assert_eq!(scored.input_tokens, 12 * 575);
    assert_eq!(
        (scored.threshold, scored.model.as_str()),
        (THRESHOLD, "jev-latest")
    );
    assert_eq!(scored.scorer, scorer(&decisions()));
    assert!(scored.skipped.is_none());
    let flagged = scored
        .scores
        .iter()
        .filter(|item| item.score >= THRESHOLD)
        .count();
    assert_eq!(flagged, 4);
    let most = service.most.load(Ordering::SeqCst);
    assert!(most <= CONCURRENCY && most > 1, "{most} at once");
    let asked = service.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 12);
    let (key, body) = &asked[0];
    assert_eq!(key.as_deref(), Some("Bearer secret-key"));
    assert_eq!(body["model"], "jev-latest");
    assert_eq!(body["state"]["agent_said"], "Done: the tests pass.");
    let question = &body["questions"]["person_pushes_back_on_agent"];
    assert_eq!(question["type"], "noul");
    assert!(
        question["instructions"]
            .as_str()
            .unwrap()
            .contains("push back")
    );
    assert!(question["criteria"]["true"].is_string());
    assert!(question["criteria"]["false"].is_string());
    let fields: Vec<_> = body["state"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(fields, ["agent_said", "person_wrote"]);
}

#[tokio::test]
async fn refusals_are_named_and_stop_the_scoring() {
    for (code, refusal) in [
        (401, Refusal::Unauthorized),
        (402, Refusal::NoCredits),
        (429, Refusal::RateLimited),
        (500, Refusal::Status(500)),
    ] {
        let service = Service {
            status: Some(code),
            ..Service::default()
        };
        let (endpoint, task) = serve(service.clone()).await;
        let scoring = score(
            &endpoint,
            "key",
            &decisions(),
            month(40),
            Duration::from_secs(5),
        )
        .await;
        task.abort();
        assert_eq!(scoring.stopped, Some(refusal));
        assert!(scoring.pushback.scores.is_empty());
        let error = refusal;
        // Nothing more is sent once the first answers come back refused.
        let asked = service.asked.lock().unwrap().len();
        assert!(asked < 40, "{asked} asked after a {code}");
        let message = crate::AppError::from(error).error.message;
        assert!(message.contains("did not write the month"), "{message}");
    }
}

#[tokio::test]
async fn scores_that_arrived_before_a_refusal_are_handed_back_and_nothing_is_retried() {
    let service = Service {
        status: Some(402),
        refuse_from: 6,
        ..Service::default()
    };
    let (endpoint, task) = serve(service.clone()).await;
    let scoring = score(
        &endpoint,
        "key",
        &decisions(),
        month(40),
        Duration::from_secs(5),
    )
    .await;
    task.abort();
    assert_eq!(scoring.stopped, Some(Refusal::NoCredits));
    let kept = scoring.pushback.scores.len();
    assert!((1..=6).contains(&kept), "{kept} kept");
    assert_eq!(scoring.pushback.input_tokens, 575 * kept as u64);
    // The refused prompt and those after it are not asked again.
    let asked = service.asked.lock().unwrap().len();
    assert!(asked < 40, "{asked} asked");
}

#[tokio::test]
async fn a_slow_answer_times_out_and_is_not_asked_again() {
    let service = Service {
        pause: Duration::from_secs(2),
        ..Service::default()
    };
    let (endpoint, task) = serve(service.clone()).await;
    let error = score(
        &endpoint,
        "key",
        &decisions(),
        month(1),
        Duration::from_millis(200),
    )
    .await;
    task.abort();
    assert_eq!(error.stopped, Some(Refusal::Timeout));
    assert_eq!(service.asked.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_service_that_cannot_be_reached_refuses_scoring() {
    // A port nothing listens on: the connection fails before anything is sent.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let endpoint = format!("http://{address}/v1/systemone");
    let error = score(
        &endpoint,
        "key",
        &decisions(),
        month(1),
        Duration::from_secs(5),
    )
    .await;
    assert_eq!(error.stopped, Some(Refusal::Unreachable));
}

#[test]
fn the_scorer_changes_with_the_model() {
    let other = Decisions {
        model: "jev-next".into(),
        ..decisions()
    };
    assert_ne!(scorer(&decisions()), scorer(&other));
    assert_eq!(scorer(&decisions()), scorer(&decisions()));
}

#[tokio::test]
async fn an_over_limit_month_stays_unmeasured_without_contacting_the_provider() {
    let decisions = decisions();
    let found = Candidates {
        kind: PromptsKind::ReflectionPromptsResult,
        prompts: u64::from(decisions.max_prompts_per_month) + 1,
        candidates: month(1),
        reused: 0,
        dropped: 0,
    };
    let result = score_missing(&decisions, found, scorer(&decisions), "http://127.0.0.1:0")
        .await
        .unwrap();
    assert!(matches!(
        result.pushback.skipped,
        Some(Skipped::TooManyPrompts)
    ));
    assert!(result.pushback.scores.is_empty());
    assert_eq!(result.pushback.input_tokens, 0);
    assert_eq!(result.stopped, None);
}

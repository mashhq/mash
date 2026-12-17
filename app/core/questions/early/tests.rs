use super::*;
use crate::core::questions::{
    Model,
    plan::{Method, Plan},
    purse::Purse,
    steps,
};
use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

fn plan(read: bool) -> Plan {
    Plan::answering(
        "Why did the build pass?",
        vec![
            Step {
                id: "notes".into(),
                need: "Stored decision".into(),
                proxy: None,
                method: Method::Memory { words: vec![] },
            },
            Step {
                id: "more".into(),
                need: "Why the build passed".into(),
                proxy: None,
                method: if read {
                    Method::ReadChats {
                        chats_from: Some("notes".into()),
                        chats: 3,
                    }
                } else {
                    Method::Extract {
                        of: vec!["notes".into()],
                        focus: "Why the build passed".into(),
                    }
                },
            },
        ],
    )
}

fn ask(plan: &Plan) -> Ask<'_> {
    Ask {
        question: "Why did the build pass?",
        plan,
        approved: None,
        pricing: None,
        planning: estimate::Tokens::default(),
    }
}

fn draft(satisfied: &[&str], missing: &[&str], handle: &str) -> Draft {
    serde_json::from_value(json!({"satisfied":satisfied,"answer":{
        "parts":[{"text":"The build passed.","cites":[handle],"figures":[]}],"unrecorded":missing
    }}))
    .unwrap()
}

#[test]
fn completeness_requires_every_need_valid_citations_and_no_missing_evidence() {
    let plan = plan(true);
    let ran = Ran {
        steps: vec![citing::tests::evidence()],
        ..Ran::default()
    };
    assert!(
        checked(draft(&["notes", "more"], &[], "e1"), &ask(&plan), &ran)
            .unwrap()
            .is_some()
    );
    assert!(
        checked(draft(&["notes"], &[], "e1"), &ask(&plan), &ran)
            .unwrap()
            .is_none()
    );
    assert!(
        checked(
            draft(&["notes", "more"], &["Exact wording is missing"], "e1"),
            &ask(&plan),
            &ran
        )
        .unwrap()
        .is_none()
    );
    assert!(checked(draft(&["notes", "more"], &[], "e99"), &ask(&plan), &ran).is_err());
    assert!(
        checked(
            draft(&["notes", "more", "invented"], &[], "e1"),
            &ask(&plan),
            &ran
        )
        .is_err()
    );
    assert!(
        checked(
            draft(&["notes", "notes", "more"], &[], "e1"),
            &ask(&plan),
            &ran
        )
        .is_err()
    );
}

#[derive(Clone)]
struct Fixture {
    complete: bool,
    calls: Arc<Mutex<Vec<Value>>>,
}

async fn query() -> Json<Value> {
    Json(
        json!({"columns":[{"name":"body","type":"text"},{"name":"source_id","type":"text"},{"name":"chat_id","type":"text"},{"name":"id","type":"text"}],
        "rows":[["The build passed.","source","chat","note"]],"truncated":false,"warnings":[],
        "provenance":{"source_revision":"fixture","sources":[],"sql":"fixture","parameters":{},"executed_at":"now","scope":null,"excluded_undated_messages":0}}),
    )
}

async fn model(State(state): State<Fixture>, Json(body): Json<Value>) -> Json<Value> {
    state.calls.lock().unwrap().push(body.clone());
    let user = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "user")
        .unwrap();
    let input: Value = serde_json::from_str(user["content"].as_str().unwrap()).unwrap();
    let answer = |handle: &str, missing: Vec<&str>| {
        json!({"parts":[{
        "text":"The build passed.","cites":[handle],"figures":[]
    }],"unrecorded":missing})
    };
    let content = if input.get("required").is_some() {
        json!({"satisfied":if state.complete { vec!["notes", "more"] } else { vec!["notes"] },
            "answer":answer("e1", if state.complete { vec![] } else { vec!["The original discussion is missing."] })})
    } else if input.get("focus").is_some() {
        json!({"claims":[{"statement":"The build passed.","cites":["e1"]}]})
    } else {
        answer("e2", vec![])
    };
    Json(
        json!({"id":"test","object":"chat.completion","created":0,"model":"fixture",
        "choices":[{"index":0,"message":{"role":"assistant","content":content.to_string()},"finish_reason":"stop"}],
        "usage":{"prompt_tokens":12,"completion_tokens":4,"total_tokens":16}}),
    )
}

async fn unavailable(
    State(state): State<Fixture>,
    Json(body): Json<Value>,
) -> axum::http::StatusCode {
    state.calls.lock().unwrap().push(body);
    axum::http::StatusCode::SERVICE_UNAVAILABLE
}

#[tokio::test]
async fn early_completion_skips_reading_and_incomplete_evidence_keeps_the_same_meter() {
    for complete in [true, false] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let paths = crate::core::service_tests::paths(directory.path(), address);
        let configuration = crate::config::load(paths.config.as_deref()).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let router = Router::new()
            .route("/v1/analytics/query", post(query))
            .route("/v1/assistant/openrouter/chat/completions", post(model))
            .route("/failure/chat/completions", post(unavailable))
            .with_state(Fixture {
                complete,
                calls: Arc::clone(&calls),
            });
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let mut model = Model {
            base_url: format!("http://{address}/v1/assistant/openrouter"),
            token: "fixture".into(),
            model: "fixture".into(),
            strong: "fixture".into(),
            reasoning: crate::config::Reasoning::default(),
        };
        let mut run = Run::new(
            &configuration,
            None,
            crate::analytics::QueryScope::default(),
            "UTC".into(),
        );
        run.model = Some(&model);
        eligibility(&run);
        let plan = plan(complete);
        plan.validate().unwrap();
        let mut ran = steps::run(&mut run, &ask(&plan)).await;
        assert!(ran.pending.is_none());
        assert_eq!(ran.early_parts.is_some(), complete);
        if complete {
            assert_eq!(ran.steps[1].state, StepState::Skipped);
            assert_eq!(
                ran.early_parts.as_ref().unwrap()[0].citations[0]
                    .record_id
                    .as_deref(),
                Some("note")
            );
            assert_eq!(run.purse.spent().requests, 1);
        } else {
            assert_eq!(ran.steps[1].state, StepState::Done);
            assert!(
                ran.unrecorded.is_empty(),
                "discard the incomplete draft's missing points"
            );
            assert_eq!(run.purse.spent().requests, 2);
            assert_eq!(
                compose::write(&mut run, ask(&plan).question, &mut ran)
                    .await
                    .unwrap()
                    .len(),
                1
            );
            assert_eq!(run.purse.spent().requests, 3);
        }
        assert_eq!(
            calls.lock().unwrap().len() as u64,
            run.purse.spent().requests
        );
        assert_eq!(
            run.purse.spent().input_tokens,
            run.purse.spent().requests * 12
        );
        run.purse = Purse::priced(0);
        assert!(answer(&mut run, &ask(&plan), &ran).await.unwrap().is_none());
        assert_eq!(calls.lock().unwrap().len(), if complete { 1 } else { 3 });
        if !complete {
            budget_paths(&configuration, &model, &calls).await;
            model.base_url = format!("http://{address}/failure");
            failed_path(&configuration, &model, &calls).await;
        }
        server.abort();
    }
}

async fn failed_path(
    configuration: &crate::config::ResolvedConfig,
    model: &Model,
    calls: &Mutex<Vec<Value>>,
) {
    let before = calls.lock().unwrap().len();
    let mut run = Run::new(
        configuration,
        None,
        crate::analytics::QueryScope::default(),
        "UTC".into(),
    );
    run.model = Some(model);
    let plan = plan(false);
    let mut ran = steps::run(&mut run, &ask(&plan)).await;
    assert!(ran.early_parts.is_none());
    assert_eq!(ran.steps[1].state, StepState::Failed);
    assert!(run.model_stopped());
    assert_eq!(ran.unrecorded.len(), 1);
    assert_eq!(
        compose::write(&mut run, ask(&plan).question, &mut ran)
            .await
            .unwrap(),
        Vec::<Part>::new()
    );
    assert_eq!(
        calls.lock().unwrap().len(),
        before + 1,
        "a failed request is not retried and stops later model work"
    );
}

async fn budget_paths(
    configuration: &crate::config::ResolvedConfig,
    model: &Model,
    calls: &Mutex<Vec<Value>>,
) {
    use crate::core::questions::search::pool::{Chapter, Pool};
    for empty in [true, false] {
        let before = calls.lock().unwrap().len();
        let mut run = Run::new(
            configuration,
            None,
            crate::analytics::QueryScope::default(),
            "UTC".into(),
        );
        run.model = Some(model);
        run.reading_pool
            .set(Pool {
                chapters: if empty {
                    vec![]
                } else {
                    vec![Chapter {
                        source_id: "source".into(),
                        chat_id: "chat".into(),
                        node: None,
                        message_id: "message".into(),
                        first: 0,
                        last: 1,
                        seeds: vec!["pinned".into()],
                        score: 1.0,
                    }]
                },
                revision: Some("fixture".into()),
                seeds: vec!["pinned".into()],
            })
            .unwrap_or_else(|_| panic!("a new run has no cached reading pool"));
        let plan = plan(true);
        let ran = steps::run(&mut run, &ask(&plan)).await;
        assert!(ran.early_parts.is_none());
        assert_eq!(ran.pending.is_some(), !empty);
        assert_eq!(
            ran.steps[1].state,
            if empty {
                StepState::Done
            } else {
                StepState::Waiting
            }
        );
        assert_eq!(
            run.purse.spent().requests,
            1,
            "the early request remains charged even with an empty reading pool"
        );
        assert_eq!(
            calls.lock().unwrap().len(),
            before + 1,
            "no chat reading is admitted without approval"
        );
    }
}

fn eligibility(run: &Run<'_>) {
    let plan = plan(true);
    let mut ask = ask(&plan);
    let mut ran = Ran {
        steps: vec![citing::tests::evidence()],
        ..Ran::default()
    };
    assert!(eligible(run, &ask, &ran));
    ask.approved = Some("already approved");
    assert!(!eligible(run, &ask, &ran));
    ask.approved = None;
    ran.steps[0].truncated = true;
    assert!(!eligible(run, &ask, &ran));
    ran.steps[0].truncated = false;
    ran.steps[0].state = StepState::Failed;
    assert!(!eligible(run, &ask, &ran));
    ran.steps[0].state = StepState::Done;
    ran.unrecorded.push("Missing evidence".into());
    assert!(!eligible(run, &ask, &ran));
    ran.unrecorded.clear();
    let item = ran.steps[0].items[0].clone();
    ran.steps[0].items = vec![item; compose::SAMPLE_ITEMS + 1];
    assert!(!eligible(run, &ask, &ran));
}

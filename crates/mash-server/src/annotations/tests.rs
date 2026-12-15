//! The annotator against a made-up model service: what it is sent, the one
//! correction, what fails Mash's checks, and that a failed request is sent
//! once and never again.
use super::writer;
use axum::{Json, Router, routing::post};
use mash_app::model::Endpoint;
use mash_app::shared::protocol::annotations::{Claim, Goal, Line, Outcome, Section, Speaker};
use mash_app::shared::server::Identity;
use mash_app::shared::server::store::PreparedAnnotation;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// Replies the made-up service gives, in turn; `None` fails with 402.
struct Fake {
    base: String,
    asked: Arc<Mutex<Vec<Value>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn fake(replies: Vec<Option<Value>>) -> Fake {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let replies = Arc::new(Mutex::new(replies.into_iter()));
    let recorded = asked.clone();
    let app = Router::new().route(
        "/chat/completions",
        post(move |Json(body): Json<Value>| {
            let recorded = recorded.clone();
            let replies = replies.clone();
            async move {
                recorded.lock().unwrap().push(body);
                let next = replies.lock().unwrap().next().flatten();
                match next {
                    Some(reply) => (
                        axum::http::StatusCode::OK,
                        Json(json!({
                            "id": "fixture", "object": "chat.completion", "created": 0,
                            "model": "fixture/model",
                            "choices": [{"index": 0, "finish_reason": "stop",
                                "message": {"role": "assistant", "content": reply.to_string()}}],
                            "usage": {"prompt_tokens": 1000, "completion_tokens": 200, "total_tokens": 1200}
                        })),
                    ),
                    None => (
                        axum::http::StatusCode::PAYMENT_REQUIRED,
                        Json(json!({"error": {"message": "no credit"}})),
                    ),
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Fake { base, asked, task }
}

fn line(id: &str, ordinal: i64, by: Speaker, text: &str) -> Line {
    Line {
        message_id: id.into(),
        ordinal,
        by,
        text: text.into(),
    }
}

fn prepared() -> PreparedAnnotation {
    let dialogue = vec![
        line(
            "p1",
            0,
            Speaker::Person,
            "Add a dark settings page, and use Svelte for it.",
        ),
        line(
            "a1",
            2,
            Speaker::Agent,
            "The build failed twice on a missing import.",
        ),
        line(
            "p2",
            4,
            Speaker::Person,
            "Keep it quiet: only actionable items.",
        ),
        line(
            "a2",
            6,
            Speaker::Agent,
            "Done: the settings page shows only actionable items.",
        ),
    ];
    PreparedAnnotation {
        scope: Identity {
            group_id: "group".into(),
            node_id: "node".into(),
            generation: String::new(),
            dimensions: 384,
        },
        fingerprint: "fingerprint".into(),
        sections: vec![Section {
            lines: dialogue.clone(),
            omitted: 3,
        }],
        dialogue,
    }
}

fn good() -> Value {
    json!({
        "goal": {"category": "build_feature", "statement": "The person asked for a dark settings page.",
                 "line": "m1", "quote": "Add a dark settings page"},
        "outcome": {"value": "done", "statement": "The agent finished the settings page.",
                    "line": "m4", "quote": "only actionable items"},
        "friction": [{"statement": "The build failed twice on a missing import.", "line": "m2",
                      "quote": "failed twice on a missing import"}],
        "choices": [
            {"kind": "technology", "subject": "Svelte", "statement": "The person chose Svelte for the page.",
             "line": "m1", "quote": "use Svelte"},
            {"kind": "design", "subject": "Quiet interface", "statement": "The person wanted only actionable items shown.",
             "line": "m3", "quote": "only actionable items"}
        ]
    })
}

/// A message's text, sent as a string or as text blocks.
fn text(content: &Value) -> String {
    content.as_str().map_or_else(
        || {
            content
                .as_array()
                .unwrap()
                .iter()
                .map(|block| block["text"].as_str().unwrap())
                .collect()
        },
        str::to_owned,
    )
}

fn endpoint(base: &str) -> Endpoint<'_> {
    Endpoint {
        base_url: base,
        token: "fixture-key",
        model: "fixture/model",
        reasoning_effort: None,
    }
}

#[tokio::test]
async fn a_good_reply_is_kept_as_facts_citing_the_lines_it_names() {
    let service = fake(vec![Some(good())]).await;
    let written = writer::annotate(&endpoint(&service.base), 8_000, &prepared())
        .await
        .unwrap();
    let facts = written.outcome.unwrap();
    assert_eq!(facts.len(), 5);
    assert_eq!(
        facts[0].claim,
        Claim::Goal {
            category: Goal::BuildFeature
        }
    );
    assert_eq!(facts[0].message_id, "p1");
    assert_eq!(
        facts[1].claim,
        Claim::Outcome {
            value: Outcome::Done
        }
    );
    assert_eq!(facts[1].message_id, "a2");
    assert_eq!(facts[4].message_id, "p2");
    assert_eq!(
        (written.input_tokens, written.output_tokens),
        (Some(1000), Some(200))
    );
    let asked = service.asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    let request = &asked[0];
    assert_eq!(
        text(&request["messages"][0]["content"]),
        writer::INSTRUCTIONS
    );
    let input: Value = serde_json::from_str(&text(&request["messages"][1]["content"])).unwrap();
    assert_eq!(input["chapters"][0]["lines"][0]["ref"], "m1");
    assert_eq!(input["chapters"][0]["lines"][0]["by"], "person");
    assert_eq!(input["chapters"][0]["omitted"], 3);
    assert!(
        request
            .get("tools")
            .is_none_or(|tools| tools.as_array().is_some_and(Vec::is_empty))
    );
    assert!(request.to_string().contains("json_schema"), "{request}");
}

#[tokio::test]
async fn one_correction_names_the_failing_fields_and_a_second_failure_is_recorded() {
    let mut wrong = good();
    wrong["goal"]["quote"] = json!("words nobody wrote");
    wrong["choices"][0]["line"] = json!("m2");
    let service = fake(vec![Some(wrong.clone()), Some(good())]).await;
    let written = writer::annotate(&endpoint(&service.base), 8_000, &prepared())
        .await
        .unwrap();
    assert!(written.outcome.is_ok());
    assert_eq!(written.input_tokens, Some(2000));
    {
        let asked = service.asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        let correction = text(&asked[1]["messages"][3]["content"]);
        assert!(correction.contains("goal.quote:"), "{correction}");
        assert!(
            correction.contains("choices[0].line: cite the person's own line"),
            "{correction}"
        );
    }
    let service = fake(vec![Some(wrong.clone()), Some(wrong)]).await;
    let written = writer::annotate(&endpoint(&service.base), 8_000, &prepared())
        .await
        .unwrap();
    let reason = written.outcome.unwrap_err();
    assert!(reason.contains("after one correction"), "{reason}");
    assert_eq!(service.asked.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_failed_request_is_an_error_and_is_sent_once() {
    let service = fake(vec![None, Some(good())]).await;
    let error = writer::annotate(&endpoint(&service.base), 8_000, &prepared())
        .await
        .err()
        .unwrap();
    assert!(
        error.error.message.contains("not retried"),
        "{}",
        error.error.message
    );
    assert_eq!(service.asked.lock().unwrap().len(), 1);
}

#[test]
fn the_reply_schema_is_strict_and_the_prompt_digest_is_stable() {
    let schema = serde_json::to_value(writer::schema()).unwrap();
    assert_eq!(schema["additionalProperties"], false);
    let mut required: Vec<&str> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect();
    required.sort_unstable();
    assert_eq!(required, ["choices", "friction", "goal", "outcome"]);
    assert_eq!(schema["properties"]["friction"]["maxItems"], 3);
    assert_eq!(schema["properties"]["choices"]["maxItems"], 6);
    assert_eq!(writer::prompt_digest(), writer::prompt_digest());
    assert_eq!(writer::prompt_digest().len(), 64);
}

#[test]
fn a_reply_that_is_not_the_object_names_the_reply() {
    let (_, refs) = writer::input(&prepared());
    let problems = writer::check("I could not do that.", &refs, &prepared()).unwrap_err();
    assert!(problems.starts_with("reply:"), "{problems}");
    let mut missing = good();
    missing.as_object_mut().unwrap().remove("outcome");
    let problems = writer::check(&missing.to_string(), &refs, &prepared()).unwrap_err();
    assert!(problems.contains("outcome"), "{problems}");
}

#[test]
fn annotation_is_off_without_configuration_or_for_another_group() {
    let off = super::Annotations::default();
    assert!(off.service("group").is_err());
    let on = super::Annotations::with_token(config(), "fixture-key");
    assert!(on.service("group").is_ok());
    let error = on.service("other").err().unwrap();
    assert!(error.error.message.contains("[annotation]"));
}

fn config() -> mash_app::shared::server::configuration::Annotation {
    #[derive(serde::Deserialize)]
    struct Wrapper {
        annotation: mash_app::shared::server::configuration::Annotation,
    }
    let wrapper: Wrapper = toml::from_str(
        "[annotation]\nbase_url='http://127.0.0.1:9/v1'\ntoken_env='MASH_FIXTURE_KEY'\nmodel='fixture/model'\n[annotation.groups.group]\n",
    )
    .unwrap();
    wrapper.annotation
}

//! The annotator's chapter pass against a made-up model service: what it is
//! sent, the one correction, what fails Mash's checks, and that a failed
//! request is sent once, never again, with why it failed.
use super::writer;
use axum::{Json, Router, routing::post};
use mash_app::model::Endpoint;
use mash_app::model::Failure;
use mash_app::shared::protocol::annotations::{ItemKind, Line, Section, Speaker};
use mash_app::shared::server::store::PreparedChapter;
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

fn line(id: &str, ordinal: i64, by: Speaker, text: &str) -> Line {
    Line {
        message_id: id.into(),
        ordinal,
        by,
        text: text.into(),
    }
}

fn prepared() -> PreparedChapter {
    let dialogue = vec![
        line(
            "p1",
            0,
            Speaker::Person,
            "Add a dark settings page, and use Svelte for it.",
        ),
        line(
            "a1",
            1,
            Speaker::Agent,
            "The build failed twice on a missing import.",
        ),
        line(
            "a2",
            2,
            Speaker::Agent,
            "Done: the settings page shows only actionable items.",
        ),
    ];
    PreparedChapter {
        section: Section {
            lines: dialogue.clone(),
            omitted: 2,
        },
        dialogue,
    }
}

fn good() -> Value {
    json!({
        "summary": [
            {"statement": "The person asked for a dark settings page.", "line": "m1", "quote": "dark settings page"},
            {"statement": "The agent finished the settings page.", "line": "m3", "quote": "only actionable items"}
        ],
        "friction": [{"statement": "The build failed twice on a missing import.", "line": "m2",
                      "quote": "failed twice on a missing import"}],
        "choices": [{"kind": "technology", "subject": "Svelte", "statement": "The person chose Svelte for the page.",
                     "line": "m1", "quote": "use Svelte"}]
    })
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
async fn a_chapter_note_cites_the_lines_it_names_with_who_wrote_them() {
    let service = fake(vec![Some(good())]).await;
    let written = writer::chapter::note(&endpoint(&service.base), 4_000, &prepared())
        .await
        .unwrap();
    let items = written.outcome.unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(items[0].kind, ItemKind::Sentence);
    assert_eq!(
        (items[0].message_id.as_str(), items[0].by),
        ("p1", Speaker::Person)
    );
    assert_eq!(items[2].kind, ItemKind::Friction);
    assert!(matches!(items[3].kind, ItemKind::Choice { .. }));
    let asked = service.asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    let input: Value = serde_json::from_str(&text(&asked[0]["messages"][1]["content"])).unwrap();
    assert_eq!(input["lines"][0]["ref"], "m1");
    assert_eq!(input["lines"][0]["by"], "person");
    assert_eq!(input["omitted"], 2);
    assert!(asked[0].to_string().contains("json_schema"));
}

#[tokio::test]
async fn one_correction_names_the_failing_fields_and_a_second_failure_is_recorded() {
    let mut wrong = good();
    wrong["summary"][0]["quote"] = json!("words that are not there");
    let service = fake(vec![Some(wrong.clone()), Some(good())]).await;
    let written = writer::chapter::note(&endpoint(&service.base), 4_000, &prepared())
        .await
        .unwrap();
    assert!(written.outcome.is_ok());
    assert_eq!(written.input_tokens, Some(2000));
    {
        let asked = service.asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        let correction = text(&asked[1]["messages"][3]["content"]);
        assert!(correction.contains("summary[0].quote:"), "{correction}");
    }
    let service = fake(vec![Some(wrong.clone()), Some(wrong)]).await;
    let written = writer::chapter::note(&endpoint(&service.base), 4_000, &prepared())
        .await
        .unwrap();
    let reason = written.outcome.unwrap_err();
    assert!(reason.contains("after one correction"), "{reason}");
    assert_eq!(service.asked.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_failed_request_is_sent_once_and_says_why() {
    let service = fake(vec![None]).await;
    let failed = writer::chapter::note(&endpoint(&service.base), 4_000, &prepared())
        .await
        .err()
        .unwrap();
    assert_eq!(failed.failure, Failure::Credit);
    assert!(failed.error.error.message.contains("credits"));
    assert_eq!(service.asked.lock().unwrap().len(), 1);
}

#[test]
fn both_schemas_are_strict_and_the_prompt_digest_is_stable() {
    for schema in [writer::chapter::schema(), writer::chat::schema()] {
        let schema = serde_json::to_value(schema).unwrap();
        assert_eq!(schema["additionalProperties"], false);
    }
    assert_eq!(writer::prompt_digest(), writer::prompt_digest());
    assert_eq!(writer::prompt_digest().len(), 64);
}

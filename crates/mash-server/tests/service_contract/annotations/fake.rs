//! A made-up OpenAI-compatible model service for annotation runs: it answers
//! each pass from what it is sent, citing the lines and items given, after a
//! delay; it counts requests and how many were in flight at once. A chapter
//! whose lines hold `FAIL-LOCAL` gets a reply that is not JSON, twice; one
//! holding `FAIL-CREDIT` gets 402, one holding `FAIL-LIMIT` 429, and
//! `refuse_after` answers 401 from that request on. Topics are named after
//! their first phrase and grouped in order. It keeps what each request
//! asked of the model's reasoning and its reply allowance. A `priced` one
//! lists the model with its prices, and its replies run to their whole
//! allowance, nearly all of it reasoning, charged at those prices.
use axum::{
    Json, Router,
    http::StatusCode,
    routing::{get, post},
};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

#[derive(Default)]
pub(in super::super) struct Counts {
    pub(in super::super) requests: AtomicU32,
    pub(in super::super) in_flight: AtomicU32,
    pub(in super::super) most: AtomicU32,
    pub(in super::super) chapters: AtomicU32,
    pub(in super::super) chats: AtomicU32,
    /// Requests that named or grouped topics.
    pub(in super::super) topics: AtomicU32,
    /// Each request's pass (`chapter`, `chat` or `topics`), reply allowance
    /// and what it asked of reasoning, in the order they came.
    pub(in super::super) asked: std::sync::Mutex<Vec<Asked>>,
}

/// What one request asked for.
#[derive(Debug, Clone)]
pub(in super::super) struct Asked {
    pub(in super::super) pass: &'static str,
    pub(in super::super) max_tokens: Option<u64>,
    pub(in super::super) reasoning_effort: Option<String>,
    pub(in super::super) reasoning: Option<Value>,
}

/// Dollars per prompt and per completion token a priced service lists.
#[derive(Clone, Copy)]
pub(in super::super) struct Prices {
    pub(in super::super) prompt: f64,
    pub(in super::super) completion: f64,
}

#[derive(Clone, Copy)]
struct Options {
    delay: Duration,
    refuse_after: Option<u32>,
    prompt: u64,
    prices: Option<Prices>,
}

pub(in super::super) struct Fake {
    pub(in super::super) base: String,
    pub(in super::super) counts: Arc<Counts>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The text of one message, sent as a string or as text blocks.
fn text(content: &Value) -> String {
    content.as_str().map_or_else(
        || {
            content
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|block| block["text"].as_str())
                .collect()
        },
        str::to_owned,
    )
}

fn quote(line: &str) -> String {
    line.chars().take(24).collect::<String>().trim().to_owned()
}

/// A chapter's note citing its first line of the person's, else its first.
fn note(input: &Value) -> Value {
    let lines = input["lines"].as_array().cloned().unwrap_or_default();
    let line = lines
        .iter()
        .find(|line| line["by"] == "person")
        .or_else(|| lines.first())
        .cloned()
        .unwrap_or_default();
    // A person's line holding `SUBJECT=<word>` makes a choice about it.
    let text = line["text"].as_str().unwrap_or_default();
    let choices: Vec<Value> = text
        .split_whitespace()
        .find_map(|word| word.strip_prefix("SUBJECT="))
        .map(|subject| {
            json!({"kind": "technology", "subject": subject,
                   "statement": "The person chose it for the fixture work.",
                   "line": line["ref"], "quote": quote(text)})
        })
        .into_iter()
        .collect();
    json!({
        "summary": [{"statement": "The person asked about the fixture work.",
                     "line": line["ref"], "quote": quote(text)}],
        "friction": [],
        "choices": choices,
    })
}

/// The chat's annotation over its chapters' notes.
fn whole(input: &Value) -> Value {
    let chapters = input["chapters"].as_array().cloned().unwrap_or_default();
    let sentences: Vec<Value> = chapters
        .iter()
        .flat_map(|chapter| chapter["items"].as_array().cloned().unwrap_or_default())
        .filter(|item| item["kind"] == "sentence")
        .collect();
    let first = sentences
        .first()
        .map_or_else(Default::default, |item| item["id"].clone());
    let last = sentences
        .last()
        .map_or_else(Default::default, |item| item["id"].clone());
    // The ending's last line shows how it ended.
    let end = input["ending"]
        .as_array()
        .and_then(|lines| lines.last())
        .cloned()
        .unwrap_or_default();
    let named: Vec<Value> = chapters
        .iter()
        .map(|chapter| {
            let n = chapter["n"].as_u64().unwrap_or(1);
            json!({"n": n, "title": format!("Fixture work part {n}"),
                   "description": format!("The fixture chapter {n} was worked through.")})
        })
        .collect();
    json!({
        "goal": {"category": "fix_bug", "statement": "The person set out to fix the fixture.", "cites": [first]},
        "outcome": {"value": "done", "statement": "The fixture work was finished.",
                    "line": end["ref"], "quote": quote(end["text"].as_str().unwrap_or_default()), "cites": [last]},
        "summary": [{"statement": "The person worked through the fixture chat to the end.", "cites": [first, last]}],
        "chapters": named,
        "friction": [],
        "choices": chapters
            .iter()
            .flat_map(|chapter| chapter["items"].as_array().cloned().unwrap_or_default())
            .filter(|item| item["kind"] == "choice")
            .map(|item| item["id"].clone())
            .collect::<Vec<_>>(),
        "topics": [
            {"phrase": "fixture annotation runs", "cites": [first]},
            {"phrase": "service contract testing", "cites": [last]}
        ],
    })
}

/// Names for topics: each after its most typical phrase.
fn names(input: &Value) -> Value {
    let topics: Vec<Value> = input["groups"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|group| {
            let phrase = group["phrases"][0].as_str().unwrap_or("topic");
            json!({"id": group["id"], "title": format!("Work on {phrase}"),
                   "description": format!("The chats worked on {phrase} together.")})
        })
        .collect();
    json!({ "topics": topics })
}

/// Subjects: spellings starting with p are PostgreSQL, the rest their own.
fn merged(input: &Value) -> Value {
    let mut postgres = Vec::new();
    let mut groups = Vec::new();
    for spelling in input["spellings"].as_array().into_iter().flatten() {
        let text = spelling["text"].as_str().unwrap_or_default();
        if text.to_lowercase().starts_with('p') {
            postgres.push(spelling["id"].clone());
        } else {
            groups.push(
                json!({"title": text, "description": format!("The tool {text}."),
                               "members": [spelling["id"]]}),
            );
        }
    }
    if !postgres.is_empty() {
        groups.push(
            json!({"title": "PostgreSQL", "description": "The relational database.",
                           "members": postgres}),
        );
    }
    json!({ "groups": groups })
}

/// Broader topics: the topics in as many groups as wanted, in order.
fn groups(input: &Value) -> Value {
    let topics = input["topics"].as_array().cloned().unwrap_or_default();
    let want = usize::try_from(input["want"].as_u64().unwrap_or(1))
        .unwrap_or(1)
        .clamp(1, topics.len().max(1));
    let size = topics.len().div_ceil(want).max(1);
    let groups: Vec<Value> = topics
        .chunks(size)
        .enumerate()
        .map(|(n, members)| {
            json!({"title": format!("Broad area {}", n + 1),
                   "description": format!("The chats under broad area {} worked on it.", n + 1),
                   "members": members.iter().map(|topic| topic["id"].clone()).collect::<Vec<_>>()})
        })
        .collect();
    json!({ "groups": groups })
}

/// A reply and its usage: 200 completion tokens charged at [`CHARGED`],
/// or with `prices` the request's whole allowance, nearly all reasoning,
/// charged at those prices.
fn answer(
    reply: &str,
    prompt: u64,
    prices: Option<Prices>,
    allowance: u64,
) -> (StatusCode, Json<Value>) {
    #[expect(clippy::cast_precision_loss, reason = "a made-up charge")]
    let (completion, reasoning, cost) = prices.map_or((200, 120, CHARGED), |prices| {
        (
            allowance,
            allowance.saturating_sub(200),
            prompt as f64 * prices.prompt + allowance as f64 * prices.completion,
        )
    });
    (
        StatusCode::OK,
        Json(json!({
            "id": "fixture", "object": "chat.completion", "created": 0, "model": "fixture/model",
            "choices": [{"index": 0, "finish_reason": "stop",
                         "message": {"role": "assistant", "content": reply}}],
            "usage": {"prompt_tokens": prompt, "completion_tokens": completion,
                      "total_tokens": prompt + completion, "cost": cost,
                      "completion_tokens_details": {"reasoning_tokens": reasoning}}
        })),
    )
}

/// The pass a request's instructions belong to.
fn pass(system: &str) -> &'static str {
    if system.contains("You name groups of topic phrases") || system.contains("into broader topics")
    {
        "topics"
    } else if system.contains("You merge the spellings") {
        "subjects"
    } else if system.contains("note of one chapter") {
        "chapter"
    } else {
        "chat"
    }
}

/// Dollars each answer says it charged, as `OpenRouter`'s usage does.
pub(in super::super) const CHARGED: f64 = 0.02;

/// `prompt` is the input tokens each answer reports.
pub(in super::super) async fn fake(
    delay: Duration,
    refuse_after: Option<u32>,
    prompt: u64,
) -> Fake {
    serve(Options {
        delay,
        refuse_after,
        prompt,
        prices: None,
    })
    .await
}

/// A service that lists `prices` and whose replies take their whole
/// allowance, charged at them.
pub(in super::super) async fn priced(delay: Duration, prompt: u64, prices: Prices) -> Fake {
    serve(Options {
        delay,
        refuse_after: None,
        prompt,
        prices: Some(prices),
    })
    .await
}

async fn serve(options: Options) -> Fake {
    let Options {
        delay,
        refuse_after,
        prompt,
        prices,
    } = options;
    let counts = Arc::new(Counts::default());
    let shared = counts.clone();
    let listing = prices.map_or_else(
        || json!({"data": []}),
        |prices| {
            json!({"data": [{"id": "fixture/model",
                "pricing": {"prompt": prices.prompt.to_string(), "completion": prices.completion.to_string()},
                "supported_parameters": ["max_tokens", "reasoning", "response_format"]}]})
        },
    );
    let app = Router::new()
        .route("/models", get(move || async move { Json(listing) }))
        .route(
            "/chat/completions",
            post(move |Json(body): Json<Value>| {
                let counts = shared.clone();
                async move {
                    let number = counts.requests.fetch_add(1, Ordering::SeqCst) + 1;
                    let now = counts.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    counts.most.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(delay).await;
                    counts.in_flight.fetch_sub(1, Ordering::SeqCst);
                    let messages = body["messages"].as_array().cloned().unwrap_or_default();
                    let system = messages
                        .first()
                        .map_or_else(Default::default, |m| text(&m["content"]));
                    let sent = messages
                        .get(1)
                        .map_or_else(Default::default, |m| text(&m["content"]));
                    let allowance = body["max_tokens"]
                        .as_u64()
                        .or_else(|| body["max_completion_tokens"].as_u64());
                    counts.asked.lock().unwrap().push(Asked {
                        pass: pass(&system),
                        max_tokens: allowance,
                        reasoning_effort: body["reasoning_effort"].as_str().map(str::to_owned),
                        reasoning: body.get("reasoning").cloned(),
                    });
                    let answer =
                        |reply: &str| answer(reply, prompt, prices, allowance.unwrap_or(0));
                    if refuse_after.is_some_and(|after| number > after) {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({"error": {"message": "bad key"}})),
                        );
                    }
                    if sent.contains("FAIL-CREDIT") {
                        return (
                            StatusCode::PAYMENT_REQUIRED,
                            Json(json!({"error": {"message": "no credit"}})),
                        );
                    }
                    if sent.contains("FAIL-LIMIT") {
                        return (
                            StatusCode::TOO_MANY_REQUESTS,
                            Json(json!({"error": {"message": "slow down"}})),
                        );
                    }
                    if sent.contains("FAIL-LOCAL") {
                        return answer("not a JSON object");
                    }
                    let input: Value = serde_json::from_str(&sent).unwrap_or_default();
                    if system.contains("You name groups of topic phrases") {
                        counts.topics.fetch_add(1, Ordering::SeqCst);
                        return answer(&names(&input).to_string());
                    }
                    if system.contains("You merge the spellings") {
                        counts.topics.fetch_add(1, Ordering::SeqCst);
                        return answer(&merged(&input).to_string());
                    }
                    if system.contains("into broader topics") {
                        counts.topics.fetch_add(1, Ordering::SeqCst);
                        return answer(&groups(&input).to_string());
                    }
                    if system.contains("note of one chapter") {
                        counts.chapters.fetch_add(1, Ordering::SeqCst);
                        answer(&note(&input).to_string())
                    } else {
                        counts.chats.fetch_add(1, Ordering::SeqCst);
                        answer(&whole(&input).to_string())
                    }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Fake { base, counts, task }
}

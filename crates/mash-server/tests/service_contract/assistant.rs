//! The model gateway over HTTP: a machine's request reaches a made-up model
//! service with the service's key and never the machine's credential, a
//! whole and a streamed reply pass back as they came, what each spent shows
//! in the group's month, and a request over the monthly limit, offering a
//! lookup outside Mash's list or in another dialect is refused before
//! anything is sent; and a question's and a Mashy turn's requests, built by
//! Mash's own model client, carry the reasoning the service configures.
use super::{FIRST, OTHER, Service};
use axum::{
    Json, Router,
    http::HeaderMap,
    response::IntoResponse,
    routing::{get, post},
};
use mash_protocol::shared::protocol::assistant::{AssistantStatus, Dialect};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The made-up model service's key, as the service's environment holds it.
const KEY: &str = "fixture-annotation-key";

/// What the made-up model service was sent: each request's bearer and body.
type Seen = Arc<Mutex<Vec<(String, Value)>>>;

/// A made-up `OpenAI`-compatible model service: it lists one model and
/// answers every request with a few words and its usage, as a stream when
/// asked for one.
async fn upstream(seen: Seen) -> (String, tokio::task::JoinHandle<()>) {
    let record = seen.clone();
    let routes = Router::new()
        .route(
            "/v1/models",
            get(move |headers: HeaderMap| {
                let seen = seen.clone();
                async move {
                    seen.lock().unwrap().push((bearer(&headers), Value::Null));
                    Json(json!({"data": [{"id": "fixture/model"}]}))
                }
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |headers: HeaderMap, Json(body): Json<Value>| {
                let streams = body["stream"] == true;
                record.lock().unwrap().push((bearer(&headers), body));
                async move {
                    let usage = json!({"prompt_tokens": 100, "completion_tokens": 20, "cost": 0.001,
                        "prompt_tokens_details": {"cached_tokens": 40}});
                    if streams {
                        let delta = json!({"choices": [{"delta": {"content": "It uses port 8080."}}]});
                        let last = json!({"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": usage});
                        let text = format!("data: {delta}\n\ndata: {last}\n\ndata: [DONE]\n\n");
                        ([("content-type", "text/event-stream")], text).into_response()
                    } else {
                        Json(json!({"id": "fixture", "object": "chat.completion", "created": 0,
                            "model": "fixture/model",
                            "choices": [{"index": 0, "message": {"role": "assistant",
                                "content": "It uses port 8080."}, "finish_reason": "stop"}],
                            "usage": usage}))
                        .into_response()
                    }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let task = tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
    (base, task)
}

fn bearer(headers: &HeaderMap) -> String {
    headers
        .get("authorization")
        .map_or_else(String::new, |value| value.to_str().unwrap().to_owned())
}

fn request(stream: bool, max_tokens: u32) -> Value {
    json!({
        "model": "fixture/model",
        "messages": [
            {"role": "system", "content": [{"type": "text", "text": "Answer from the fixture."}]},
            {"role": "user", "content": "Which port does the fixture use?"}
        ],
        "tools": [{"type": "function", "function": {"name": "search", "description": "Search.",
            "parameters": {"type": "object"}}}],
        "tool_choice": "auto",
        "max_tokens": max_tokens,
        "stream": stream,
        "reasoning_effort": "high"
    })
}

async fn status(service: &Service, token: &str) -> AssistantStatus {
    let response = service.get("assistant", token).await;
    assert!(response.status().is_success());
    response.json().await.unwrap()
}

async fn complete(service: &Service, route: &str, body: &Value) -> (u16, String) {
    let response = service.post(route, FIRST, body).await;
    (response.status().as_u16(), response.text().await.unwrap())
}

#[tokio::test]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_assistant_forwards_with_the_services_key_and_holds_the_groups_month() {
    let seen = Seen::default();
    let (base, task) = upstream(seen.clone()).await;
    let service = Service::with_table(&format!(
        "[assistant]\nbase_url={base:?}\ntoken_env='MASH_TEST_ANNOTATION_KEY'\nmodel='fixture/model'\nreasoning_effort='low'\n[assistant.groups.\"GROUP\"]\nmonthly_token_limit=10000\n"
    ));
    let route = "assistant/openai/chat/completions";
    let offered = status(&service, FIRST).await;
    assert!(offered.enabled, "{:?}", offered.unavailable);
    assert_eq!(offered.model.as_deref(), Some("fixture/model"));
    assert_eq!(offered.reflection_model.as_deref(), Some("fixture/model"));
    assert_eq!(offered.dialect, Some(Dialect::Openai));
    let month = offered.month.unwrap();
    assert_eq!((month.input_tokens, month.output_tokens), (0, 0));
    assert_eq!(month.cached_input_tokens, Some(0));
    assert_eq!(month.token_limit, Some(10_000));

    // The listing passes through.
    let listing = service.get("assistant/openai/models", FIRST).await;
    assert!(listing.status().is_success());
    let listing: Value = listing.json().await.unwrap();
    assert_eq!(listing["data"][0]["id"], "fixture/model");

    // A whole reply, then a streamed one, each as the model service sent it.
    let (code, whole) = complete(&service, route, &request(false, 1_000)).await;
    assert_eq!(code, 200, "{whole}");
    let whole: Value = serde_json::from_str(&whole).unwrap();
    assert_eq!(
        whole["choices"][0]["message"]["content"],
        "It uses port 8080."
    );
    let (code, streamed) = complete(&service, route, &request(true, 1_000)).await;
    assert_eq!(code, 200, "{streamed}");
    assert!(streamed.contains("It uses port 8080.") && streamed.ends_with("data: [DONE]\n\n"));
    let month = status(&service, FIRST).await.month.unwrap();
    assert_eq!((month.input_tokens, month.output_tokens), (200, 40));
    // What the model service read from its prompt cache is reported too.
    assert_eq!(month.cached_input_tokens, Some(80));
    assert!((month.cost_usd.unwrap() - 0.002).abs() < 1e-9);
    assert!(!month.cost_estimated);

    // Refused before anything is sent: a lookup outside Mash's list, another
    // dialect, a model the service does not configure, and a reply that
    // could pass the month's limit.
    let sent = seen.lock().unwrap().len();
    let mut shell = request(false, 1_000);
    shell["tools"][0]["function"]["name"] = json!("shell");
    let (code, refused) = complete(&service, route, &shell).await;
    assert_eq!(code, 400, "{refused}");
    assert!(refused.contains("read-only lookups"), "{refused}");
    let (code, _) = complete(
        &service,
        "assistant/openrouter/chat/completions",
        &request(false, 1_000),
    )
    .await;
    assert_eq!(code, 400);
    let mut other = request(false, 1_000);
    other["model"] = json!("fixture/other");
    assert_eq!(complete(&service, route, &other).await.0, 400);
    let (code, over) = complete(&service, route, &request(false, 16_000)).await;
    assert_eq!(code, 429, "{over}");
    assert!(over.contains("10000 tokens"), "{over}");
    assert_eq!(seen.lock().unwrap().len(), sent, "nothing more was sent");

    // Every request reached the model service with the service's key, the
    // configured reasoning effort, and never a machine's credential.
    for (bearer, body) in seen.lock().unwrap().iter() {
        assert_eq!(bearer, &format!("Bearer {KEY}"));
        assert!(!bearer.contains(FIRST));
        if !body.is_null() {
            assert_eq!(body["reasoning_effort"], "low");
        }
    }

    // Another group gets nothing.
    let elsewhere = status(&service, OTHER).await;
    assert!(!elsewhere.enabled && elsewhere.model.is_none() && elsewhere.month.is_none());
    let refused = service.post(route, OTHER, &request(false, 1_000)).await;
    assert_eq!(refused.status().as_u16(), 400);
    assert_eq!(seen.lock().unwrap().len(), sent);
    service.cleanup().await;
    task.abort();
}

/// What a question asks for, as Mash's model client checks it.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Answer {
    port: u16,
}

/// A question's structured request and a Mashy turn, each built by Mash's
/// own model client against the gateway with a reasoning effort of the
/// client's, reach the model service with the one the service configures.
#[tokio::test]
#[ignore = "requires mash-server, disposable PostgreSQL and Qdrant"]
async fn http_assistant_sends_questions_and_mashy_with_the_configured_reasoning() {
    use futures_util::StreamExt as _;
    use mash_llm::{Definition, Endpoint, Limits, Message, Tool};
    use mash_search::config::{Reasoning, ReasoningEffort};
    let seen = Seen::default();
    let (base, task) = upstream(seen.clone()).await;
    let service = Service::with_table(&format!(
        "[assistant]\nbase_url={base:?}\ntoken_env='MASH_TEST_ANNOTATION_KEY'\nmodel='fixture/model'\nreasoning_effort='low'\n[assistant.groups.\"GROUP\"]\n"
    ));
    let gateway = mash_llm::gateway::base_url(service.url(), Dialect::Openai);
    // A question's request: a schema, the client's own effort, sent once
    // and corrected once, as the reply is not the schema's.
    let endpoint = Endpoint {
        base_url: &gateway,
        token: FIRST,
        model: "fixture/model",
        reasoning: Reasoning {
            effort: Some(ReasoningEffort::High),
            max_tokens: None,
        },
    };
    let limits = Limits {
        max_tokens: 1_000,
        timeout: std::time::Duration::from_secs(30),
        max_request: 64 * 1024,
        max_response: 64 * 1024,
    };
    let written = mash_llm::exchange(
        &endpoint,
        limits,
        (
            "Answer from the fixture.",
            mash_llm::schema::strict_for::<Answer>(),
        ),
        "Which port does the fixture use?".to_owned(),
        |answer: Answer| Ok::<_, String>(answer.port),
        None,
    )
    .await
    .unwrap();
    assert_eq!(written.requests, 2, "asked, then corrected once");
    // A Mashy turn, streamed with a lookup offered.
    let assistant = mash_search::config::Assistant {
        base_url: gateway.clone(),
        token_env: "MASH_NODE_TOKEN".into(),
        model: "fixture/model".into(),
        reflection_model: None,
        reflection_max_tokens: None,
        reasoning_effort: Some(ReasoningEffort::High),
        max_reasoning_tokens: None,
        enabled: true,
        annotate: false,
        annotation_reasoning_effort: None,
        background: None,
        tool_sets: mash_model::assistant_tools::ToolSets::new(),
    };
    let tools = [Tool {
        r#type: "function",
        function: Definition {
            name: "search".into(),
            description: "Search.".into(),
            parameters: json!({"type": "object"}),
        },
    }];
    let mut stream = mash_llm::stream(
        &assistant,
        FIRST,
        &[Message::text(
            "user",
            "Which port does the fixture use?".into(),
        )],
        &tools,
        1_000,
        std::time::Duration::from_secs(30),
    )
    .unwrap();
    while let Some(item) = stream.next().await {
        item.unwrap();
    }
    let sent = seen.lock().unwrap().clone();
    let bodies: Vec<&Value> = sent
        .iter()
        .map(|(_, body)| body)
        .filter(|body| !body.is_null())
        .collect();
    assert_eq!(bodies.len(), 3, "two question requests and Mashy's");
    assert_eq!(bodies[0]["response_format"]["type"], "json_schema");
    assert_eq!(bodies[2]["stream"], true);
    for body in bodies {
        assert_eq!(body["reasoning_effort"], "low", "{body}");
        assert!(body.get("reasoning").is_none(), "{body}");
    }
    service.cleanup().await;
    task.abort();
}

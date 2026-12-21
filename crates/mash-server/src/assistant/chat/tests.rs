use super::{Event, Reader, Reason, lookups, prompt};

#[test]
fn assistant_routing_id_is_stable_and_scoped_to_the_authenticated_machine() {
    let mut identity = crate::Identity {
        group_id: "group".into(),
        node_id: "machine".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let session = super::session_id(&identity, "conversation");
    assert_eq!(session, super::session_id(&identity, "conversation"));
    assert_ne!(session, super::session_id(&identity, "another"));
    identity.node_id = "other".into();
    assert_ne!(session, super::session_id(&identity, "conversation"));
    identity.node_id = "machine".into();
    identity.group_id = "other".into();
    assert_ne!(session, super::session_id(&identity, "conversation"));
}
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use futures_util::StreamExt as _;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const MODEL: &str = "fixture/model";

mod caller_tools;
mod handoff;
mod project_tools;
mod replay;

fn sse(delta: &Value, finish: &str) -> String {
    format!(
        "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        json!({"id":"fixture","object":"chat.completion.chunk","created":0,"model":MODEL,
            "choices":[{"index":0,"delta":delta}]}),
        json!({"id":"fixture","object":"chat.completion.chunk","created":0,"model":MODEL,
            "choices":[{"index":0,"delta":{},"finish_reason":finish}],
            "usage":{"prompt_tokens":12,"completion_tokens":9,"total_tokens":21}}),
    )
}

fn tool(index: usize, id: &str, name: &str, arguments: &str) -> Value {
    json!({ "index": index, "id": id, "type": "function",
        "function": { "name": name, "arguments": arguments } })
}

async fn ask(
    seeded: bool,
    provider: impl Fn(usize, &Value) -> (StatusCode, String) + Clone + Send + Sync + 'static,
) -> (Vec<Event>, Vec<Value>) {
    let (events, requests, _) = ask_timed("How do I look up a chat?", seeded, provider).await;
    (events, requests)
}

#[derive(Debug)]
struct Timing {
    first_answer_ms: Option<u128>,
    total_ms: u128,
}

async fn ask_timed(
    question: &str,
    seeded: bool,
    provider: impl Fn(usize, &Value) -> (StatusCode, String) + Clone + Send + Sync + 'static,
) -> (Vec<Event>, Vec<Value>, Timing) {
    ask_messages(
        json!([{"role":"user","content":question}]),
        false,
        seeded,
        provider,
    )
    .await
}

async fn ask_messages(
    turns: Value,
    handoff: bool,
    seeded: bool,
    provider: impl Fn(usize, &Value) -> (StatusCode, String) + Clone + Send + Sync + 'static,
) -> (Vec<Event>, Vec<Value>, Timing) {
    ask_request(turns, handoff, seeded, None, provider).await
}

async fn ask_request(
    turns: Value,
    handoff: bool,
    seeded: bool,
    caller: Option<Value>,
    provider: impl Fn(usize, &Value) -> (StatusCode, String) + Clone + Send + Sync + 'static,
) -> (Vec<Event>, Vec<Value>, Timing) {
    let messages = Arc::new(Mutex::new(Vec::new()));
    let captured = messages.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
    let route = Router::new().route(
        "/v1/chat/completions",
        post(move |headers: HeaderMap, Json(body): Json<Value>| {
            let captured = captured.clone();
            let provider = provider.clone();
            async move {
                assert_eq!(headers["authorization"], "Bearer fixture-assistant-key");
                let mut requests = captured.lock().unwrap();
                let (status, answer) = provider(requests.len(), &body);
                requests.push(body);
                (status, [("content-type", "text/event-stream")], answer)
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, route).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let service =
        crate::test_support::Service::start_analytics_with_assistant(directory.path(), &base_url)
            .await;
    if seeded {
        service.seed_history(&chat()).await;
        service.store.history().mutate_record(&service.identity, &serde_json::from_value(json!({
            "operation_id":"fixture-decision",
            "change":{
                "action":"create",
                "scope":{"kind":"chat","id":"fixture-chat"},
                "body":{
                    "statement":"Use port 8080.",
                    "rationale":"It matches the fixture router.",
                    "review":"established",
                    "details":{"kind":"decision","state":"accepted","decided_by":"user"},
                    "recorded_by":"test"
                },
                "evidence":[{"message_id":"fixture-message","quote":"The fixture uses port 8080.","purpose":"endorsement"}]
            }
        })).unwrap()).await.unwrap();
    }
    let started = std::time::Instant::now();
    let question = json!({"ask":{"utc_offset":0,"messages":turns}});
    let (path, body) = if let Some(caller) = caller {
        (
            "ask-with-tools",
            json!({"question":question,"caller":caller}),
        )
    } else {
        ("ask", question)
    };
    let mut request = crate::test_support::client()
        .post(format!("{}/v1/assistant/{path}", service.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .header("x-mash-group", &service.identity.group_id)
        .header("x-mash-node", &service.identity.node_id);
    if handoff {
        request = request.header(super::HANDOFF_HEADER, "1");
    }
    let response = request.json(&body).send().await.unwrap();
    if response.status() != StatusCode::OK {
        let status = response.status();
        panic!("{status}: {}", response.text().await.unwrap());
    }
    let (events, timing) = timed_events(response, started).await;
    // This fixture owns a disposable database and never creates search views.
    drop(service);
    server.abort();
    let requests = std::mem::take(&mut *messages.lock().unwrap());
    (events, requests, timing)
}

async fn timed_events(
    response: reqwest::Response,
    started: std::time::Instant,
) -> (Vec<Event>, Timing) {
    let mut stream = response.bytes_stream();
    let mut partial = Vec::new();
    let mut events = Vec::new();
    let mut first_answer_ms = None;
    while let Some(bytes) = stream.next().await {
        partial.extend_from_slice(&bytes.unwrap());
        let Some(last) = partial.iter().rposition(|byte| *byte == b'\n') else {
            continue;
        };
        for line in partial[..=last].split(|byte| *byte == b'\n') {
            let Some(data) = line.strip_prefix(b"data:") else {
                continue;
            };
            let event: Event = serde_json::from_slice(data).unwrap();
            match &event {
                Event::Searching => first_answer_ms = None,
                Event::Text { delta } if !delta.trim().is_empty() && first_answer_ms.is_none() => {
                    first_answer_ms = Some(started.elapsed().as_millis());
                }
                _ => {}
            }
            events.push(event);
        }
        partial.drain(..=last);
    }
    (
        events,
        Timing {
            first_answer_ms,
            total_ms: started.elapsed().as_millis(),
        },
    )
}

fn chat() -> mash_ingest::Chat {
    use mash_model::{
        role::Role,
        tools::{Activity, Execution, ExecutionStatus, ToolResult},
    };
    let message = |id: &str, ordinal, role, content: &str, tools| mash_ingest::NormalizedMessage {
        source: None,
        id: id.into(),
        ordinal,
        context: mash_model::message_context::MessageContext::Linear,
        role,
        content: content.into(),
        dialogue_text: None,
        created_at: Some(1_000 + ordinal * 100),
        attachments: Vec::new(),
        tools,
        origin: mash_model::message_origin::MessageOrigin::Person,
    };
    mash_ingest::Chat {
        id: "fixture-chat".into(),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file("assistant-chat-fixture"),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: Some("/work/atlas".into()),
        repository: Some("https://github.com/example/atlas".into()),
        title: Some("Chat from canonical history".into()),
        created_at: Some(1_000),
        updated_at: Some(1_300),
        messages: vec![
            message(
                "fixture-message",
                0,
                Role::User,
                "The fixture uses port 8080.",
                Activity::default(),
            ),
            message(
                "fixture-call",
                1,
                Role::Assistant,
                "Run the fixture.",
                Activity::call(Some("fixture_tool"), Some("fixture-call-key"), None),
            ),
            message(
                "fixture-result",
                2,
                Role::Tool,
                "private-fixture-tool-output-canary",
                Activity {
                    tool_results: vec![ToolResult {
                        execution: Some(Execution {
                            status: Some(ExecutionStatus::Failed),
                            ..Execution::default()
                        }),
                        call_id: Some("fixture-call-key".into()),
                        is_error: Some(true),
                    }],
                    ..Activity::default()
                },
            ),
            message(
                "fixture-followup",
                3,
                Role::Assistant,
                "I mentioned https://github.com/example/atlas/pull/42.",
                Activity::default(),
            ),
        ]
        .into(),
    }
}

#[tokio::test]
async fn advanced_history_grounds_links_without_exposing_raw_tool_output() {
    let (events, requests) = ask(true, |turn, body| {
        let response = match turn {
            0 => sse(&json!({"tool_calls":[
                tool(0,"chat","read_chat",r#"{"chat_id":"fixture-chat"}"#),
                tool(1,"unknown","trace_change",r#"{"message_id":"unshown"}"#),
            ]}), "tool_calls"),
            1 => {
                assert!(body.to_string().contains("Find that message with a lookup first"));
                sse(&json!({"tool_calls":[
                    tool(0,"resume","resume_context",r#"{"chat_id":"fixture-chat"}"#),
                    tool(1,"failure","explain_failure",r#"{"chat_id":"fixture-chat","tool":"fixture_tool"}"#),
                    tool(2,"trace","trace_change",r#"{"message_id":"fixture-message"}"#),
                    tool(3,"decision","decision_history",r#"{"scope":{"chat_id":"fixture-chat"}}"#),
                ]}), "tool_calls")
            }
            2 => {
                let content = body.to_string();
                for evidence in ["The fixture uses port 8080.", "tool_failure", "status: failed",
                    "message_id=fixture-result", "relation: mentioned", "github.com/example/atlas#42",
                    "It matches the fixture router."] {
                    assert!(content.contains(evidence), "{evidence}: {content}");
                }
                assert!(!content.contains("private-fixture-tool-output-canary"));
                sse(&json!({"tool_calls":[
                    tool(0,"failure-message","read_message",r#"{"message_id":"fixture-result"}"#),
                ]}), "tool_calls")
            }
            3 => {
                let result = body["messages"].as_array().unwrap().iter()
                    .find(|message| message["role"] == "tool" && message["tool_call_id"] == "failure-message")
                    .expect("the explicit message lookup reached the model").to_string();
                assert!(result.contains("The selected message has no dialogue to show."));
                assert!(result.contains("I mentioned https://github.com/example/atlas/pull/42."));
                assert!(!body.to_string().contains("private-fixture-tool-output-canary"));
                sse(&json!({"content":"The [fixture failed](chat:fixture-chat?message=fixture-result)."}), "stop")
            }
            _ => panic!("unexpected model turn"),
        };
        (StatusCode::OK, response)
    }).await;
    assert_eq!(requests.len(), 4);
    let text: String = events
        .iter()
        .filter_map(|event| match event {
            Event::Text { delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        text.contains("](chat:fixture-chat?message=fixture-result)"),
        "{text}"
    );
}

#[tokio::test]
async fn grounded_chat_runs_only_the_server_allowlist_and_streams_typed_events() {
    let (events, requests) = ask(true, |turn, body| {
        assert_eq!(body["model"], MODEL);
        assert_eq!(body["stream"], true);
        let response = if turn == 0 {
            sse(&json!({"tool_calls":[
                tool(0,"doc","docs",r#"{"page":"search"}"#),
                tool(1,"transcript","read_chat",r#"{"chat_id":"fixture-chat"}"#),
                tool(2,"forbidden","shell",r#"{"command":"echo not-an-allowed-lookup"}"#)
            ]}), "tool_calls")
        } else {
            assert_eq!(turn, 1);
            let messages = body["messages"].as_array().unwrap();
            assert!(messages.iter().any(|message| message["role"] == "tool" && message.to_string().contains("search")));
            assert!(messages.iter().any(|message| message["role"] == "tool" && message.to_string().contains("The fixture uses port 8080.")));
            assert!(!messages.iter().any(|message| message.to_string().contains("not-an-allowed-lookup")));
            sse(&json!({"content":"Open [search](docs:search). [Port](chat:fixture-chat?at=0) [unknown](chat:unseen?message=fake)"}), "stop")
        };
        (StatusCode::OK, response)
    }).await;
    assert_eq!(requests.len(), 2);
    assert!(matches!(events.first(), Some(Event::Searching)));
    let text = events
        .iter()
        .filter_map(|event| match event {
            Event::Text { delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect::<String>();
    assert!(text.contains("](docs:search)"), "{text}");
    assert!(text.contains("](chat:fixture-chat?message="), "{text}");
    assert!(!text.contains("chat:unseen"), "{text}");
    assert_eq!(events.last(), Some(&Event::Done { partial: true }));
}

#[tokio::test]
async fn a_provider_refusal_is_streamed_once_without_retry() {
    let (events, requests) = ask(false, |_, _| (StatusCode::FORBIDDEN, String::new())).await;
    assert_eq!(requests.len(), 1);
    assert!(matches!(
        events.as_slice(),
        [Event::Failed {
            reason: Reason::Refused,
            ..
        }]
    ));
}

#[tokio::test]
async fn grounded_chat_limits_model_lookups_and_reports_a_partial_answer() {
    let (events, requests) = ask(false, |turn, body| {
        let response = if turn == 0 {
            let calls: Vec<_> = (0..=super::MAX_LOOKUPS)
                .map(|index| {
                    tool(
                        index,
                        &format!("call-{index}"),
                        "docs",
                        r#"{"page":"search"}"#,
                    )
                })
                .collect();
            sse(&json!({"tool_calls": calls}), "tool_calls")
        } else {
            assert_eq!(turn, 1);
            let messages = body["messages"].as_array().unwrap();
            let results = messages
                .iter()
                .filter(|message| message["role"] == "tool")
                .collect::<Vec<_>>();
            assert_eq!(results.len(), super::MAX_LOOKUPS + 1);
            assert!(
                results
                    .last()
                    .unwrap()
                    .to_string()
                    .contains("No more lookups")
            );
            sse(&json!({"content":"I found the search guide."}), "stop")
        };
        (StatusCode::OK, response)
    })
    .await;
    assert_eq!(requests.len(), 2);
    assert_eq!(events.last(), Some(&Event::Done { partial: true }));
}

#[test]
fn question_context_and_lookup_schema_are_bounded() {
    let reader = Reader::new(120, "machine".into());
    let passage = format!("{} unbounded", "x".repeat(4_000));
    let prompt = prompt::instructions(&reader, None, Some(&passage), false);
    assert!(prompt.contains("UTC+02:00"));
    assert!(!prompt.contains("unbounded"));
    let offered = lookups::tools();
    assert_eq!(offered.len(), 20);
    assert!(
        offered
            .iter()
            .all(|tool| lookups::offered(&tool.function.name))
    );
    assert!(!lookups::offered("shell"));
    assert!(!lookups::offered("lookup"));
}

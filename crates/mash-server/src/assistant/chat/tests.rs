use super::{Event, Reader, Reason, lookups, prompt};
use axum::{
    Json, Router,
    http::{HeaderMap, StatusCode},
    routing::post,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const MODEL: &str = "fixture/model";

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
        crate::test_support::Service::start_with_assistant(directory.path(), &base_url).await;
    if seeded {
        service.seed(&chat()).await;
    }
    let response = crate::test_support::client()
        .post(format!("{}/v1/assistant/ask", service.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .header("x-mash-group", &service.identity.group_id)
        .header("x-mash-node", &service.identity.node_id)
        .json(&json!({"ask":{"messages":[{"role":"user","content":"How do I look up a chat?"}]}}))
        .send()
        .await
        .unwrap();
    let status = response.status();
    let body = response.text().await.unwrap();
    service.cleanup().await;
    server.abort();
    assert_eq!(status, StatusCode::OK, "{body}");
    let events = body
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let requests = std::mem::take(&mut *messages.lock().unwrap());
    (events, requests)
}

fn chat() -> mash_ingest::Chat {
    mash_ingest::Chat {
        id: "fixture-chat".into(),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file("assistant-chat-fixture"),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some("Chat from canonical history".into()),
        created_at: None,
        updated_at: None,
        messages: vec![mash_ingest::NormalizedMessage {
            source: None,
            id: "fixture-message".into(),
            ordinal: 0,
            context: mash_model::message_context::MessageContext::Root,
            role: mash_model::role::Role::User,
            content: "The fixture uses port 8080.".into(),
            dialogue_text: None,
            created_at: Some(1_000),
            attachments: Vec::new(),
            tools: mash_model::tools::Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }]
        .into(),
    }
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
    assert_eq!(offered.len(), 12);
    assert!(
        offered
            .iter()
            .all(|tool| lookups::offered(&tool.function.name))
    );
    assert!(!lookups::offered("shell"));
    assert!(!lookups::offered("lookup"));
}

use super::*;
use axum::{
    Json, Router,
    response::{Sse, sse::Event},
    routing::post,
};
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;

fn chunk(text: &str, finish: Option<&str>) -> Event {
    Event::default()
        .json_data(json!({
            "id":"test", "object":"chat.completion.chunk", "created":0, "model":"fixture",
            "choices":[{"index":0,"delta":{"content":text},"finish_reason":finish}]
        }))
        .unwrap()
}

async fn run(finish: &str) -> Result<Reply, Failed> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!(
        "http://{}/v1/assistant/openrouter",
        listener.local_addr().unwrap()
    );
    let (send, receive) = mpsc::channel::<Event>(2);
    let receive = Arc::new(Mutex::new(Some(receive)));
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let app = Router::new().route(
        "/v1/assistant/openrouter/chat/completions",
        post(move |Json(body): Json<Value>| {
            let receive = receive.lock().unwrap().take().expect("one request only");
            seen.fetch_add(1, Ordering::SeqCst);
            async move {
                assert_eq!(body["stream"], true);
                assert_eq!(body["stream_options"]["include_usage"], true);
                assert_eq!(body["response_format"]["type"], "json_schema");
                assert_eq!(body["response_format"]["json_schema"]["strict"], true);
                let events = futures_util::stream::unfold(receive, |mut receive| async {
                    receive
                        .recv()
                        .await
                        .map(|event| (Ok::<_, Infallible>(event), receive))
                });
                Sse::new(events)
            }
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let endpoint = Endpoint {
        base_url: &base,
        token: "fixture",
        model: "fixture",
        reasoning: crate::config::Reasoning::default(),
    };
    let limits = Limits {
        max_tokens: 100,
        timeout: Duration::from_secs(5),
        max_request: 4096,
        max_response: 8192,
    };
    let messages = [Message::text("user", "Write an answer".into())];
    let schema = schemars::Schema::try_from(json!({
        "type":"object", "properties":{"answer":{"type":"string"}},
        "required":["answer"], "additionalProperties":false
    }))
    .unwrap();
    let (observed, mut observations) = mpsc::unbounded_channel();
    let mut observe = move |text: &str| {
        observed.send(text.to_owned()).unwrap();
    };
    send.send(chunk("{\"answer\":\"", None)).await.unwrap();
    let drive = async {
        assert_eq!(observations.recv().await.as_deref(), Some("{\"answer\":\""));
        // The rest of the response does not exist until the caller has seen
        // its first text. Buffering the whole reply would deadlock this test.
        send.send(chunk("yes\"}", None)).await.unwrap();
        send.send(chunk("", Some(finish))).await.unwrap();
        send.send(Event::default().json_data(json!({
            "id":"test", "object":"chat.completion.chunk", "created":0, "model":"fixture", "choices":[],
            "usage":{"prompt_tokens":12, "completion_tokens":4, "total_tokens":16, "cost":0.002,
                "completion_tokens_details":{"reasoning_tokens":2}, "prompt_tokens_details":{"cached_tokens":3}}
        })).unwrap()).await.unwrap();
        send.send(Event::default().data("[DONE]")).await.unwrap();
        drop(send);
    };
    let (reply, ()) = tokio::time::timeout(Duration::from_secs(6), async {
        tokio::join!(
            streamed(&endpoint, &messages, schema, limits, &mut observe),
            drive
        )
    })
    .await
    .expect("text arrives before the provider finishes");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "no model request is retried"
    );
    server.abort();
    reply
}

#[tokio::test]
async fn structured_text_arrives_before_completion_with_reported_usage_and_cost() {
    let reply = run("stop").await.unwrap();
    assert_eq!(reply.text, "{\"answer\":\"yes\"}");
    assert_eq!(reply.input_tokens, Some(12));
    assert_eq!(reply.output_tokens, Some(4));
    assert_eq!(reply.accounting.charged_usd, Some(0.002));
    assert_eq!(reply.accounting.reasoning_tokens, Some(2));
    assert_eq!(reply.accounting.cached_input_tokens, Some(3));
}

#[tokio::test]
async fn a_length_limited_stream_fails_and_keeps_its_reported_charge() {
    let failed = run("length").await.unwrap_err();
    assert_eq!(failed.failure, Failure::Length);
    let used = failed.used.unwrap();
    assert_eq!(used.input_tokens, Some(12));
    assert_eq!(used.output_tokens, Some(4));
    assert_eq!(used.accounting.charged_usd, Some(0.002));
}

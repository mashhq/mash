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
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct Answer {
    answer: u32,
}

fn reply(answer: u32) -> Vec<Result<Event, Infallible>> {
    let chunk = json!({
        "id":"test", "object":"chat.completion.chunk", "created":0, "model":"fixture",
        "choices":[{"index":0,"delta":{"content":format!("{{\"answer\":{answer}}}")},"finish_reason":"stop"}]
    });
    let used = json!({
        "id":"test", "object":"chat.completion.chunk", "created":0, "model":"fixture", "choices":[],
        "usage":{"prompt_tokens":12, "completion_tokens":4, "total_tokens":16, "cost":0.002}
    });
    vec![
        Ok(Event::default().json_data(chunk).unwrap()),
        Ok(Event::default().json_data(used).unwrap()),
        Ok(Event::default().data("[DONE]")),
    ]
}

#[tokio::test]
async fn streamed_correction_resets_output_and_every_request_uses_the_same_meter() {
    for (correct, ceiling, requests) in [(true, 10_000, 2), (false, 10_000, 2), (true, 0, 0)] {
        exercise(correct, ceiling, requests).await;
    }
}

async fn exercise(correct: bool, ceiling: u64, requests: u64) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!(
        "http://{}/v1/assistant/openrouter",
        listener.local_addr().unwrap()
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let app = Router::new().route(
        "/v1/assistant/openrouter/chat/completions",
        post(move |Json(body): Json<Value>| {
            let call = seen.fetch_add(1, Ordering::SeqCst);
            async move {
                if call > 0 {
                    assert_eq!(call, 1, "at most one correction");
                    assert_eq!(body["messages"].as_array().unwrap().len(), 4);
                    assert!(
                        body["messages"][3]["content"]
                            .as_str()
                            .unwrap()
                            .contains("answer must be 42")
                    );
                }
                let answer = if call == 1 && correct { 42 } else { 41 };
                Sse::new(futures_util::stream::iter(reply(answer)))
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
    let meter = Meter::new(None, vec![spend::Limit::Tokens(ceiling)]);
    let mut observed = Vec::new();
    let result = exchange_with_progress(
        &endpoint,
        limits,
        ("Write the answer", crate::schema::strict_for::<Answer>()),
        "What is the answer?".into(),
        |draft: Answer| {
            (draft.answer == 42)
                .then_some(draft.answer)
                .ok_or_else(|| "answer must be 42".into())
        },
        Some(&meter),
        &mut |text| observed.push(text.map(str::to_owned)),
    )
    .await;
    assert_eq!(calls.load(Ordering::SeqCst) as u64, requests);
    assert_eq!(meter.spent().requests, requests);
    assert_eq!(meter.spent().input_tokens, requests * 12);
    assert_eq!(meter.spent().output_tokens, requests * 4);
    if ceiling == 0 {
        assert_eq!(result.err().unwrap().failure, Failure::Limit);
        assert_eq!(observed, [None]);
    } else {
        let written = result.unwrap();
        assert_eq!(written.requests, 2);
        assert_eq!(
            written
                .used
                .iter()
                .map(|used| used.accounting.charged_usd.unwrap())
                .sum::<f64>(),
            0.004
        );
        assert_eq!(written.outcome.is_ok(), correct);
        assert_eq!(observed[0], None);
        assert_eq!(observed[1].as_deref(), Some("{\"answer\":41}"));
        assert_eq!(
            observed[2], None,
            "the first draft is cleared before correction text"
        );
        assert_eq!(
            observed.last().unwrap().is_none(),
            !correct,
            "a failed correction clears its partial text"
        );
    }
    server.abort();
}

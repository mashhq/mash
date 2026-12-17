use super::*;
use crate::core::questions::{Model, progress::Progress, purse::Purse, run::Run, steps::Ran};
use axum::{
    Json, Router,
    response::{Sse, sse::Event},
    routing::post,
};
use serde_json::{Value, json};
use std::{convert::Infallible, sync::Arc, time::Duration};
use tokio::sync::Notify;

fn frame(text: &str, finish: Option<&str>) -> Event {
    Event::default()
        .json_data(json!({
            "id":"test", "object":"chat.completion.chunk", "created":0, "model":"fixture",
            "choices":[{"index":0,"delta":{"content":text},"finish_reason":finish}]
        }))
        .unwrap()
}

#[tokio::test]
async fn composition_emits_a_checked_citation_before_completion_and_settles_usage() {
    let release = Arc::new(Notify::new());
    let held = Arc::clone(&release);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let model = Model {
        base_url: format!(
            "http://{}/v1/assistant/openrouter",
            listener.local_addr().unwrap()
        ),
        token: "fixture".into(),
        model: "fixture".into(),
        strong: "fixture".into(),
        reasoning: crate::config::Reasoning::default(),
    };
    let app = Router::new().route("/v1/assistant/openrouter/chat/completions", post(move |Json(body): Json<Value>| {
        let held = Arc::clone(&held);
        async move {
            assert_eq!(body["stream"], true);
            assert_eq!(body["response_format"]["type"], "json_schema");
            Sse::new(async_stream::stream! {
                yield Ok::<_, Infallible>(frame(r#"{"parts":[{"text":"The build passed.","cites":["e1"],"figures":[]}"#, None));
                held.notified().await;
                yield Ok(frame(r#"],"unrecorded":[]}"#, Some("stop")));
                yield Ok(Event::default().json_data(json!({
                    "id":"test", "object":"chat.completion.chunk", "created":0, "model":"fixture", "choices":[],
                    "usage":{"prompt_tokens":12, "completion_tokens":4, "total_tokens":16, "cost":0.002}
                })).unwrap());
                yield Ok(Event::default().data("[DONE]"));
            })
        }
    }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, "version=1\nproviders={}\n").unwrap();
    let configuration = crate::config::load(Some(&path)).unwrap();
    let mut run = Run::new(
        &configuration,
        None,
        crate::analytics::QueryScope::default(),
        "UTC".into(),
    );
    run.model = Some(&model);
    run.purse = Purse::priced(100_000);
    let (progress, mut snapshots) = Progress::channel();
    run.progress = progress;
    let mut ran = Ran {
        steps: vec![citing::tests::evidence()],
        ..Ran::default()
    };
    let observe = async {
        loop {
            snapshots.changed().await.unwrap();
            let snapshot = snapshots.borrow_and_update().clone();
            if let Some(part) = snapshot.parts.first() {
                assert_eq!(part.text, "The build passed.");
                assert_eq!(part.citations[0].message_id.as_deref(), Some("message"));
                release.notify_one();
                break;
            }
        }
    };
    let (answer, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(write(&mut run, "What happened?", &mut ran), observe)
    })
    .await
    .expect("checked parts must arrive before the provider is released");
    assert_eq!(answer.unwrap().len(), 1);
    let spent = run.purse.spent();
    assert_eq!(spent.requests, 1);
    assert_eq!(spent.input_tokens, 12);
    assert_eq!(spent.output_tokens, 4);
    assert_eq!(spent.cost(None).0, Some(0.002));
    server.abort();
}

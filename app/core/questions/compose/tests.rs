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
            let input: Value = serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
            assert_eq!(input["time_zone"], "Europe/Berlin");
            assert_eq!(input["scope"], serde_json::to_value(crate::analytics::QueryScope::default()).unwrap());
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
        "Europe/Berlin".into(),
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

#[test]
fn omitted_selection_and_source_lines_are_not_presented_as_empty_lookups() {
    let mut selected = citing::tests::evidence();
    selected.id = "selected".into();
    selected.items = vec![selected.items[0].clone(); 9];
    selected.chats = 3;
    selected.truncated = true;
    let mut extracted = citing::tests::evidence();
    extracted.id = "extracted".into();
    let mut claim = extracted.items[0].clone();
    claim.handle = "e2".into();
    claim.kind = "claim".into();
    claim.text = "The build passed after the configuration changed.".into();
    claim.cites = vec![extracted.items[0].handle.clone()];
    extracted.items.push(claim);
    let steps = [selected, extracted];
    let input = serde_json::to_value(evidence("What happened?", &steps, &[])).unwrap();
    let selection = &input["steps"][0];
    assert_eq!(selection["state"], "done");
    assert_eq!(selection["available_items"], 9);
    assert_eq!(selection["omitted_items"], 9);
    assert_eq!(selection["chats"], 3);
    assert_eq!(selection["truncated"], true);
    assert_eq!(selection["items"], json!([]));
    let extracted = &input["steps"][1];
    assert_eq!(extracted["available_items"], 2);
    assert_eq!(extracted["omitted_items"], 1);
    assert_eq!(extracted["items"].as_array().unwrap().len(), 1);
    assert_eq!(extracted["items"][0]["handle"], "e2");
}

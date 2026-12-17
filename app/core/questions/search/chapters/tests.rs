use super::*;
use crate::analytics::{Query, QueryScope};
use crate::core::questions::{Model, purse::Purse};
use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

type Arrived = mpsc::UnboundedSender<(usize, oneshot::Sender<()>)>;

async fn query(Json(query): Json<Query>) -> Json<Value> {
    let chat = query.selection.unwrap().chats.unwrap()[0].chat_id.clone();
    Json(json!({
        "columns":[
            {"name":"role","type":"text"}, {"name":"dialogue_text","type":"text"},
            {"name":"id","type":"text"}, {"name":"ordinal","type":"integer"}
        ],
        "rows":[
            ["user",format!("Evidence alpha from {chat}"),format!("message-{chat}-alpha"),0],
            ["user",format!("Evidence beta from {chat}"),format!("message-{chat}-beta"),1],
            ["user",format!("Evidence gamma from {chat}"),format!("message-{chat}-gamma"),2]
        ],
        "truncated":false,"warnings":[],
        "provenance":{"source_revision":"fixture","sources":[],"sql":query.sql,
            "parameters":{},"executed_at":"now","scope":null,"excluded_undated_messages":0}
    }))
}

async fn model(State(arrived): State<Arrived>, Json(body): Json<Value>) -> Json<Value> {
    let messages = body["messages"].as_array().unwrap();
    let user = messages
        .iter()
        .find(|message| message["role"] == "user")
        .unwrap();
    let input: Value = serde_json::from_str(user["content"].as_str().unwrap()).unwrap();
    let items = input["items"].as_array().unwrap();
    assert!(items.iter().all(|item| item["chat_id"].as_str().is_some()));
    let chapters = items.len() / 3;
    assert_eq!(input["max_claims"], chapters * 8);
    assert_eq!(body["max_tokens"], chapters * 1500);
    assert_eq!(
        body["response_format"]["json_schema"]["schema"]["properties"]["claims"]["maxItems"],
        chapters * 8
    );
    let (release, wait) = oneshot::channel();
    arrived.send((items.len(), release)).unwrap();
    wait.await.unwrap();
    let mut claims: Vec<_> = items
        .iter()
        .map(|item| {
            json!({
                "statement":item["text"],"cites":[item["handle"]]
            })
        })
        .collect();
    claims.push(json!({"statement":"The work had related evidence.",
        "cites":[items.first().unwrap()["handle"], items.last().unwrap()["handle"]]}));
    Json(json!({
        "id":"test","object":"chat.completion","created":0,"model":"fixture",
        "choices":[{"index":0,"message":{"role":"assistant",
            "content":json!({"claims":claims}).to_string()},"finish_reason":"stop"}],
        "usage":{"prompt_tokens":12,"completion_tokens":4,"total_tokens":16}
    }))
}

async fn next(
    receiver: &mut mpsc::UnboundedReceiver<(usize, oneshot::Sender<()>)>,
) -> (usize, oneshot::Sender<()>) {
    tokio::time::timeout(Duration::from_secs(5), receiver.recv())
        .await
        .expect("independent model batches must overlap")
        .expect("model request arrived")
}

#[tokio::test]
async fn chapter_batches_reduce_calls_overlap_and_preserve_every_citation() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let paths = crate::core::service_tests::paths(directory.path(), address);
    let configuration = crate::config::load(paths.config.as_deref()).unwrap();
    let (arrived, mut arrivals) = mpsc::unbounded_channel();
    let router = Router::new()
        .route("/v1/analytics/query", post(query))
        .route("/v1/assistant/openrouter/chat/completions", post(model))
        .with_state(arrived);
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let model = Model {
        base_url: format!("http://{address}/v1/assistant/openrouter"),
        token: "fixture".into(),
        model: "fixture".into(),
        strong: "fixture".into(),
        reasoning: crate::config::Reasoning::default(),
    };
    let mut run = Run::new(&configuration, None, QueryScope::default(), "UTC".into());
    run.model = Some(&model);
    run.purse = Purse::priced(1_000_000);
    let chapters: Vec<_> = (0..22)
        .map(|index| Chapter {
            source_id: "source".into(),
            node: Some("fixture".into()),
            chat_id: format!("chat{index}"),
            message_id: format!("message{index}"),
            first: 0,
            last: 2,
            seeds: vec!["pinned".into()],
            score: 0.0,
        })
        .collect();
    let drive = async {
        let mut held = Vec::new();
        for _ in 0..4 {
            held.push(next(&mut arrivals).await);
        }
        assert!(held.iter().all(|(size, _)| *size == 12));
        assert!(
            arrivals.try_recv().is_err(),
            "at most four admitted model requests"
        );
        held.pop().unwrap().1.send(()).unwrap();
        for _ in 0..2 {
            next(&mut arrivals).await.1.send(()).unwrap();
        }
        for (_, release) in held.into_iter().rev() {
            release.send(()).unwrap();
        }
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(15), async {
        tokio::join!(read(&run, "What happened?", "evidence", &chapters), drive)
    })
    .await
    .expect("all six batched calls settle");
    let found = result.unwrap();
    assert_eq!(found.read, 22);
    assert_eq!(run.purse.spent().requests, 6);
    assert_citations(found);
    assert!(arrivals.try_recv().is_err());
    // A refused batch is not counted as read and sends no extra model call.
    run.purse = Purse::priced(0);
    let refused = read(&run, "What happened?", "evidence", &chapters)
        .await
        .unwrap();
    assert_eq!(refused.read, 0);
    assert_eq!(run.purse.spent().requests, 0);
    assert!(arrivals.try_recv().is_err());
    server.abort();
}

fn assert_citations(found: Collected) {
    let claims: Vec<_> = found
        .items
        .iter()
        .filter(|item| item.kind == "claim")
        .collect();
    assert_eq!(claims.len(), 72);
    assert_eq!(
        found
            .items
            .iter()
            .filter(|item| item.kind == "line")
            .count(),
        66
    );
    assert_eq!(found.tokens, (72, 24));
    for (index, item) in claims
        .iter()
        .filter(|item| item.cites.len() == 1)
        .enumerate()
    {
        let chat = index / 3;
        let label = ["alpha", "beta", "gamma"][index % 3];
        assert_eq!(item.chat_id, Some(format!("chat{chat}")));
        assert_eq!(item.message_id, Some(format!("message-chat{chat}-{label}")));
        assert_eq!(item.cites.len(), 1);
    }
    let combined = claims.iter().find(|item| item.cites.len() == 2).unwrap();
    let draft = serde_json::from_value(json!({"parts":[{
        "text":combined.text,"cites":[combined.handle],"figures":[]
    }],"unrecorded":[]}))
    .unwrap();
    let step = crate::core::questions::plan::Step {
        id: "read".into(),
        need: "Evidence".into(),
        proxy: None,
        method: crate::core::questions::plan::Method::ReadChats {
            chats_from: None,
            chats: 12,
        },
    };
    let mut result = crate::core::questions::steps::begun(&step);
    result.items = found.items;
    let steps = [result];
    let (parts, _) =
        crate::core::questions::citing::check(draft, "What happened?", &steps).unwrap();
    assert_eq!(parts[0].citations.len(), 2);
    assert_ne!(parts[0].citations[0].chat_id, parts[0].citations[1].chat_id);
    let shown =
        serde_json::to_value(crate::core::questions::compose::evidence("q", &steps, &[])).unwrap();
    assert!(
        shown["steps"][0]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] == "claim")
    );
}

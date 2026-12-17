use super::super::{chapters, pool::Chapter};
use crate::analytics::{Query, QueryScope};
use crate::core::questions::run::Run;
use axum::{Json, Router, extract::State, routing::post};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

type Arrived = mpsc::UnboundedSender<(String, oneshot::Sender<()>)>;

async fn query(State(arrived): State<Arrived>, Json(query): Json<Query>) -> Json<Value> {
    let chat = query.selection.unwrap().chats.unwrap()[0].chat_id.clone();
    let (release, wait) = oneshot::channel();
    arrived.send((chat.clone(), release)).unwrap();
    wait.await.unwrap();
    Json(json!({
        "columns":[
            {"name":"role", "type":"text"}, {"name":"dialogue_text", "type":"text"},
            {"name":"id", "type":"text"}, {"name":"ordinal", "type":"integer"}
        ],
        "rows":[["user", format!("Evidence from {chat}"), format!("message-{chat}"), 0]],
        "truncated":false, "warnings":[],
        "provenance":{
            "source_revision":"fixture", "sources":[], "sql":query.sql, "parameters":{},
            "executed_at":"now", "scope":null, "excluded_undated_messages":0
        }
    }))
}

async fn next(
    arrivals: &mut mpsc::UnboundedReceiver<(String, oneshot::Sender<()>)>,
) -> (String, oneshot::Sender<()>) {
    tokio::time::timeout(Duration::from_secs(5), arrivals.recv())
        .await
        .expect("independent chapter reads must overlap")
        .expect("chapter reached the service")
}

#[tokio::test]
async fn chapters_overlap_refill_and_keep_evidence_in_candidate_order() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let directory = tempfile::tempdir().unwrap();
    let paths = crate::core::service_tests::paths(directory.path(), listener.local_addr().unwrap());
    let configuration = crate::config::load(paths.config.as_deref()).unwrap();
    let (arrived, mut arrivals) = mpsc::unbounded_channel();
    let app = Router::new()
        .route("/v1/analytics/query", post(query))
        .with_state(arrived);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let run = Run::new(&configuration, None, QueryScope::default(), "UTC".into());
    let chapters: Vec<Chapter> = (0..6)
        .map(|index| super::chapter(&format!("chat{index}"), 0, &["pinned"]))
        .collect();
    let drive = async {
        // The analytics client admits two requests. Keep the oldest blocked
        // while all five later chapters finish, across the four-reader bound.
        let (oldest, release) = next(&mut arrivals).await;
        assert_eq!(oldest, "chat0");
        for _ in 1..6 {
            next(&mut arrivals).await.1.send(()).unwrap();
        }
        release.send(()).unwrap();
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            chapters::read(&run, "What happened?", "evidence", &chapters),
            drive
        )
    })
    .await
    .expect("all chapter requests settle");
    let found = result.unwrap();
    assert_eq!(found.read, 6);
    assert_eq!(found.tokens, (0, 0), "caller reading makes no model calls");
    let chats: Vec<_> = found
        .items
        .iter()
        .map(|item| item.chat_id.as_deref())
        .collect();
    assert_eq!(
        chats,
        (0..6)
            .map(|index| Some(format!("chat{index}")))
            .collect::<Vec<_>>()
            .iter()
            .map(Option::as_deref)
            .collect::<Vec<_>>()
    );
    let handles: std::collections::BTreeSet<_> =
        found.items.iter().map(|item| &item.handle).collect();
    assert_eq!(handles.len(), 6);
    assert!(arrivals.try_recv().is_err(), "each chapter was read once");
    server.abort();
}

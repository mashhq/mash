use super::*;
use crate::analytics::{Column, Provenance, Query, ResultSet};
use axum::{Json, Router, extract::State, routing::post};
use tokio::sync::mpsc;

fn candidate(source: &str, chat: &str, message: &str) -> Candidate {
    let matched = serde_json::from_value(serde_json::json!({
        "message_id": message, "node_id": "desktop", "role": "user",
        "created_at": null, "snippet": "A".repeat(700),
        "projection_span": {"start_char":0,"end_char":700},
        "rerank_score": null, "fusion_score":1.0, "copies":[]
    }))
    .unwrap();
    (source.into(), chat.into(), "desktop".into(), matched)
}

async fn query(
    State(sender): State<mpsc::UnboundedSender<Query>>,
    Json(input): Json<Query>,
) -> Json<ResultSet> {
    crate::analytics::sql::check(
        &input.sql,
        &input.parameters.keys().cloned().collect::<Vec<_>>(),
    )
    .unwrap();
    sender.send(input.clone()).unwrap();
    Json(ResultSet {
        columns: ["source_id", "chat_id", "id", "ordinal"]
            .map(|name| Column {
                name: name.into(),
                kind: "text".into(),
            })
            .to_vec(),
        rows: vec![vec![
            Scalar::Text("source-a".into()),
            Scalar::Text("chat-a".into()),
            Scalar::Text("message-a".into()),
            Scalar::Integer(1),
        ]],
        truncated: false,
        warnings: vec![],
        provenance: Provenance {
            source_revision: "current".into(),
            sources: vec![],
            sql: input.sql,
            parameters: input.parameters,
            executed_at: "2026-12-17T10:00:00Z".into(),
            scope: input.selection,
            excluded_undated_messages: 0,
            coverage: vec![],
        },
    })
}

#[tokio::test]
async fn search_releases_only_canonical_message_tuples_within_every_filter() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (sender, mut received) = mpsc::unbounded_channel();
    let app = Router::new()
        .route("/v1/analytics/query", post(query))
        .with_state(sender);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, format!("version=1\nproviders={{}}\n[server]\napi_url='http://{address}'\ngroup_id='personal'\nnode_id='desktop'\ntoken_env='MASH_TEST_API_TOKEN'\n")).unwrap();
    let configuration = crate::config::load(Some(&path)).unwrap();
    let scope: QueryScope = serde_json::from_value(serde_json::json!({
        "chats":[{"source_id":"source-a","chat_id":"chat-a"}],
        "projects":["project-a"],"start":1000,"end":2000,
        "agents":["codex"],"exporters":["fixture"],"sources":["source-a"],
        "topics":["topic-a"],"subjects":["subject-a"],"exclude_subagents":true
    }))
    .unwrap();
    let mut context = Context::new(
        &configuration,
        Some(vec!["desktop".into()]),
        scope.clone(),
        "UTC".into(),
    );
    let found = checked(
        &mut context,
        vec![
            candidate("source-a", "chat-a", "message-a"),
            candidate("source-b", "chat-a", "message-a"),
            candidate("source-a", "chat-b", "message-a"),
            candidate("source-a", "chat-a", "message-b"),
        ],
    )
    .await
    .unwrap();
    let request = received.try_recv().unwrap();
    assert_eq!(request.nodes, Some(vec!["desktop".into()]));
    let mut actual = request.selection.unwrap();
    actual.chats.as_mut().unwrap().dedup();
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::to_value(scope).unwrap()
    );
    assert_eq!(found.items.len(), 1);
    assert_eq!(found.items[0].message_id.as_deref(), Some("message-a"));
    assert_eq!(found.items[0].text.chars().count(), 600);
    assert_eq!(found.revision.as_deref(), Some("current"));
    assert!(
        found.truncated,
        "ranked search is a sample even when verification fits"
    );
    let empty = checked(&mut context, vec![]).await.unwrap();
    assert!(empty.items.is_empty() && empty.truncated);
    assert!(received.try_recv().is_err());
    server.abort();
}

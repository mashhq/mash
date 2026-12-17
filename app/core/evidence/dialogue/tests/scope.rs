use super::*;
use crate::analytics::Query;
use axum::{Json, Router, extract::State, routing::post};
use tokio::sync::mpsc;

async fn query(
    State(sender): State<mpsc::UnboundedSender<Query>>,
    Json(input): Json<Query>,
) -> Json<ResultSet> {
    sender.send(input).unwrap();
    Json(result("", 0))
}

#[tokio::test]
async fn requested_chat_cannot_widen_the_reports_scope() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (sender, mut received) = mpsc::unbounded_channel();
    let app = Router::new()
        .route("/v1/analytics/query", post(query))
        .with_state(sender);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("node.toml");
    std::fs::write(&path, format!(
        "version=1\nproviders={{}}\n[server]\napi_url=\"http://{address}\"\ngroup_id=\"personal\"\nnode_id=\"desktop\"\ntoken_env=\"MASH_TEST_API_TOKEN\"\n"
    )).unwrap();
    let configuration = crate::config::load(Some(&path)).unwrap();
    let allowed = ChatRef {
        source_id: "source-a".into(),
        chat_id: "allowed".into(),
    };
    let scope = QueryScope {
        chats: Some(vec![allowed.clone()]),
        projects: Some(vec!["project-a".into()]),
        start: Some(1_000),
        end: Some(2_000),
        ..QueryScope::default()
    };
    for (chat, expected) in [
        (allowed.clone(), vec![allowed]),
        (
            ChatRef {
                source_id: "source-a".into(),
                chat_id: "outside".into(),
            },
            vec![],
        ),
    ] {
        let page = read(
            &configuration,
            Some(vec!["desktop".into()]),
            scope.clone(),
            Read {
                chat,
                after: Some(17),
                limit: 3,
            },
        )
        .await
        .unwrap();
        assert!(page.messages.is_empty());
        let query = received.try_recv().unwrap();
        assert_eq!(query.nodes, Some(vec!["desktop".into()]));
        assert_eq!(query.limits.max_rows, 4);
        assert_eq!(query.parameters.get("after"), Some(&Scalar::Integer(17)));
        let actual = query.selection.unwrap();
        assert_eq!(actual.chats, Some(expected));
        assert_eq!(actual.projects, scope.projects);
        assert_eq!(actual.start, scope.start);
        assert_eq!(actual.end, scope.end);
    }
    server.abort();
}

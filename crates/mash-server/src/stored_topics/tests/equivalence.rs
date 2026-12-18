//! The selected result keeps the existing scoped analytical representation.
use super::{Service, analytics, chat, publish, read, stored_topics};
use analytics::Scalar;

async fn sql(fixture: &Service, scope: analytics::QueryScope, statement: &str) -> Vec<Vec<Scalar>> {
    fixture
        .store
        .history()
        .analyze(
            &fixture.identity,
            std::slice::from_ref(&fixture.identity.node_id),
            &analytics::Query {
                nodes: None,
                selection: Some(scope),
                sql: statement.into(),
                parameters: std::collections::BTreeMap::new(),
                limits: analytics::Limits::default(),
            },
        )
        .await
        .unwrap()
        .rows
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn stored_topics_http_metadata_matches_scoped_catalog_and_graph_evidence() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Service::start(directory.path()).await;
    fixture
        .seed(&chat("visible", "postgres migration database"))
        .await;
    fixture
        .seed(&chat("excluded", "excludedsecret confidential"))
        .await;
    publish(&fixture).await;
    let all = read(
        &fixture,
        &stored_topics::Query::default(),
        mash_model::service_protocol::PROTOCOL,
    )
    .await;
    let source = all
        .members
        .iter()
        .find(|member| member.chat_id == "visible")
        .unwrap()
        .source_id
        .clone();
    let query = stored_topics::Query {
        nodes: None,
        selection: analytics::QueryScope {
            chats: Some(vec![analytics::ChatRef {
                source_id: source,
                chat_id: "visible".into(),
            }]),
            ..Default::default()
        },
    };
    let selected = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
    let expected = selected
        .topics
        .iter()
        .map(|topic| {
            vec![
                Scalar::Text(topic.id.clone()),
                Scalar::Integer(i64::from(topic.level)),
                topic.parent_id.clone().map_or(Scalar::Null, Scalar::Text),
                topic.title.clone().map_or(Scalar::Null, Scalar::Text),
                topic.description.clone().map_or(Scalar::Null, Scalar::Text),
                Scalar::Integer(topic.chats.try_into().unwrap()),
                Scalar::Integer(topic.turns.try_into().unwrap()),
            ]
        })
        .collect::<Vec<_>>();
    assert_eq!(sql(&fixture, query.selection.clone(), "SELECT topic_id,level,parent_id,title,description,chats,phrases FROM topics ORDER BY level,topic_id").await, expected);
    assert_eq!(
        sql(
            &fixture,
            query.selection,
            "SELECT message_id FROM graph_edges WHERE relation='in_topic'"
        )
        .await,
        vec![vec![Scalar::Text("visible-prompt".into())]]
    );
    fixture.cleanup().await;
}

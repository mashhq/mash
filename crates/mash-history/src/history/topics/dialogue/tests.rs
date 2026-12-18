use super::*;
use crate::history::analytics::{Limits, Query, QueryScope, Scalar};
use crate::history::{
    replace_chat,
    tests::{chat, message},
};
use crate::role::Role;
use crate::shared::server::Identity;
use std::collections::BTreeMap;

const TOPIC: &str = "0000000000000001";

async fn put(store: &HistoryStore, identity: &Identity, id: &str, text: &str) {
    let mut record = chat();
    record.id = id.into();
    let mut ask = message(&format!("message-{id}"), 0, Role::User);
    ask.chat_id = id.into();
    ask.content = text.into();
    ask.projection = text.into();
    let mut transaction = store.write(identity).await.unwrap();
    replace_chat(&mut transaction, identity, &record, &[ask])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

fn built(snapshot: DialogueSnapshot) -> (DialogueCertificate, Vec<TopicRow>, Vec<DialogueMember>) {
    let members: Vec<DialogueMember> = snapshot
        .inputs
        .into_iter()
        .map(|mut input| {
            input.vector = vec![1.0, 0.0];
            let terms = input
                .text
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            DialogueMember {
                input,
                topic_id: Some(TOPIC.into()),
                similarity: Some(1.0),
                terms,
            }
        })
        .collect();
    let rows = vec![TopicRow {
        id: TOPIC.into(),
        level: 0,
        parent_id: None,
        title: Some("excludedsecretproject".into()),
        description: Some("Dialogue about excludedsecretproject.".into()),
        centroid: vec![1.0, 0.0],
        named_from: members
            .iter()
            .map(|member| super::super::chat_key(&member.input.node_id, &member.input.chat_id))
            .collect(),
        written_at: 1,
    }];
    (snapshot.certificate, rows, members)
}

async fn fixture() -> (HistoryStore, Identity, Identity) {
    let store = HistoryStore::for_test_with_analytics().await.unwrap();
    let group = crate::history::token().unwrap();
    let first = crate::history::node_identity(&group, "first");
    let second = crate::history::node_identity(&group, "second");
    store.admit(&first).await.unwrap();
    store.admit(&second).await.unwrap();
    put(&store, &first, "public", "postgres migration database").await;
    put(
        &store,
        &second,
        "private",
        "excludedsecretproject architecture",
    )
    .await;
    (store, first, second)
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
async fn postgres_dialogue_topics_certify_real_masked_turns_and_never_publish_old_generations() {
    let (store, first, second) = fixture().await;
    let allowed = vec![
        first.node_id.clone(),
        second.node_id.clone(),
        "empty-authorized".into(),
    ];
    let snapshot = store
        .dialogue_topics_snapshot(&first.group_id, &allowed, "fixture-recipe")
        .await
        .unwrap();
    assert_eq!(snapshot.inputs.len(), 2);
    assert_eq!(snapshot.certificate.sources.len(), 3);
    assert!(
        snapshot
            .certificate
            .sources
            .iter()
            .any(|source| source.node_id == "empty-authorized" && source.revision.is_none())
    );
    assert!(snapshot.inputs.iter().all(|input| !input.turn_id.is_empty()
        && input.message_ids.len() == 1
        && input.fingerprint.len() == 64));
    let (expected, topics, members) = built(snapshot);
    assert!(
        store
            .publish_dialogue_topics(&first.group_id, &expected, &topics, &members, &[], 1)
            .await
            .unwrap()
    );
    assert!(
        !store
            .publish_dialogue_topics(&first.group_id, &expected, &topics, &members, &[], 2)
            .await
            .unwrap()
    );
    let current = store
        .dialogue_topics_certificate(&first.group_id, &allowed, "fixture-recipe")
        .await
        .unwrap();
    assert_eq!(current.generation, 1);
    let cached = store
        .dialogue_topics_snapshot(&first.group_id, &allowed, "fixture-recipe")
        .await
        .unwrap();
    assert!(cached.inputs.iter().all(|input| input.vector == [1.0, 0.0]));
    let changed = store
        .dialogue_topics_snapshot(&first.group_id, &allowed, "other-recipe")
        .await
        .unwrap();
    assert!(changed.inputs.iter().all(|input| input.vector.is_empty()));
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
async fn postgres_dialogue_topics_scope_labels_counts_and_graph_without_annotation_membership() {
    let (store, first, second) = fixture().await;
    let allowed = vec![first.node_id.clone(), second.node_id.clone()];
    let snapshot = store
        .dialogue_topics_snapshot(&first.group_id, &allowed, "fixture-recipe")
        .await
        .unwrap();
    let (expected, mut topics, mut members) = built(snapshot);
    for member in &mut members {
        if member.input.node_id == second.node_id {
            member.input.vector = vec![0.0, 1.0];
        }
    }
    topics[0].centroid = vec![0.5_f32.sqrt(), 0.5_f32.sqrt()];
    assert!(
        store
            .publish_dialogue_topics(&first.group_id, &expected, &topics, &members, &[], 1)
            .await
            .unwrap()
    );
    let request = Query {
        nodes: Some(vec![first.node_id.clone()]),
        selection: None,
        sql: "SELECT topic_id,title,chats,phrases FROM topics".into(),
        parameters: BTreeMap::new(),
        limits: Limits::default(),
    };
    let result = store.analyze(&first, &allowed, &request).await.unwrap();
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0][2], Scalar::Integer(1));
    assert_eq!(result.rows[0][3], Scalar::Integer(1));
    let Scalar::Text(title) = &result.rows[0][1] else {
        panic!("missing scoped keyword title")
    };
    assert!(!title.contains("excludedsecretproject"));
    assert!(title.contains("postgres"));
    let request = Query {
        sql: "SELECT count(*) FROM graph_edges WHERE relation='in_topic'".into(),
        ..request
    };
    let result = store.analyze(&first, &allowed, &request).await.unwrap();
    assert_eq!(result.rows, [vec![Scalar::Integer(1)]]);
    let notes = store
        .chat_topics(&first.group_id, &first.node_id, "public")
        .await
        .unwrap();
    assert_ne!(notes.len(), 0);
    assert!(
        notes
            .iter()
            .all(|topic| !topic.phrase.contains("excludedsecretproject"))
    );
    let source_id: String =
        sqlx::query_scalar("SELECT instance FROM mash.machines WHERE group_id=$1 AND node_id=$2")
            .bind(&first.group_id)
            .bind(&first.node_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    let request = Query {
        sql: "SELECT topic_id,title,chats FROM topics".into(),
        nodes: None,
        selection: Some(QueryScope {
            chats: Some(vec![crate::history::analytics::ChatRef {
                source_id,
                chat_id: "public".into(),
            }]),
            ..Default::default()
        }),
        parameters: BTreeMap::new(),
        limits: Limits::default(),
    };
    let result = store.analyze(&first, &allowed, &request).await.unwrap();
    assert_eq!(result.rows[0][2], Scalar::Integer(1));
    assert!(!format!("{:?}", result.rows).contains("excludedsecretproject"));
    let selected = store
        .selected_dialogue_topics(
            &first,
            &allowed,
            &crate::history::analytics::SourceQuery {
                nodes: Some(vec![first.node_id.clone()]),
                selection: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(selected.topics.len(), 1);
    assert_eq!(selected.topics[0].centroid, [1.0, 0.0]);
    assert_eq!(selected.members.len(), 1);
    assert_eq!(selected.topics[0].chats, 1);
    assert_eq!(selected.processed_turns, 1);
    assert_eq!(selected.selected_turns, 1);
    assert_eq!(
        selected.freshness,
        crate::history::analytics::TopicFreshness::Current
    );
    assert!(
        !serde_json::to_string(&selected)
            .unwrap()
            .contains("excludedsecretproject")
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
async fn postgres_dialogue_topics_refuse_canonical_writes_empty_source_changes_and_forget_races() {
    let (store, first, second) = fixture().await;
    let allowed = vec![first.node_id.clone(), second.node_id.clone()];
    let snapshot = store
        .dialogue_topics_snapshot(&first.group_id, &allowed, "fixture-recipe")
        .await
        .unwrap();
    let (expected, topics, members) = built(snapshot);
    put(&store, &first, "new", "different canonical input").await;
    assert!(
        !store
            .publish_dialogue_topics(&first.group_id, &expected, &topics, &members, &[], 1)
            .await
            .unwrap()
    );
    let snapshot = store
        .dialogue_topics_snapshot(&first.group_id, &allowed, "fixture-recipe")
        .await
        .unwrap();
    let (expected, topics, members) = built(snapshot);
    let empty = crate::history::node_identity(&first.group_id, "empty-admitted");
    store.admit(&empty).await.unwrap();
    assert!(
        !store
            .publish_dialogue_topics(&first.group_id, &expected, &topics, &members, &[], 1)
            .await
            .unwrap()
    );
    let snapshot = store
        .dialogue_topics_snapshot(&first.group_id, &allowed, "fixture-recipe")
        .await
        .unwrap();
    let (expected, topics, members) = built(snapshot);
    let publish =
        store.publish_dialogue_topics(&first.group_id, &expected, &topics, &members, &[], 1);
    let forget = store.forget(&second, "private");
    let (published, forgotten) = tokio::join!(publish, forget);
    published.unwrap();
    forgotten.unwrap();
    let count:i64=sqlx::query_scalar("SELECT count(*) FROM mash.topic_dialogue WHERE group_id=$1 AND node_id=$2 AND chat_id='private'").bind(&first.group_id).bind(&second.node_id).fetch_one(&store.pool).await.unwrap();
    assert_eq!(count, 0);
    assert!(
        !store
            .publish_dialogue_topics(&first.group_id, &expected, &topics, &members, &[], 2)
            .await
            .unwrap()
    );
}

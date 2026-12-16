//! Topics in PostgreSQL: the phrases wanted from chats' latest annotations,
//! kept with their vectors and placed, a hierarchy replaced whole, read
//! through the scoped views, the builder and a topic selection, counted in
//! coverage, and forgotten with a chat: its phrases deleted and every name
//! shown them cleared.
use super::*;
use crate::history::KeptAnnotation;
use crate::history::analytics::{self, Scalar, builder};
use crate::history::{
    replace_chat,
    tests::{chat, message},
};
use crate::role::Role;
use crate::shared::protocol::annotations::{Annotator, Claim, Fact};
use crate::shared::server::Identity;
use std::collections::BTreeMap;

fn kept<'a>(chat: &'a str, facts: &'a [Fact]) -> KeptAnnotation<'a> {
    KeptAnnotation {
        chat,
        annotator: Annotator::ChatFacets,
        annotator_version: 2,
        model: "fixture/model",
        fingerprint: "first",
        prompt_digest: "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
        run_id: Some("run"),
        outcome: Ok(facts),
        input_tokens: Some(1200),
        output_tokens: Some(300),
    }
}

fn text(value: &str) -> Scalar {
    Scalar::Text(value.into())
}

async fn rows(store: &HistoryStore, identity: &Identity, sql: &str) -> Vec<Vec<Scalar>> {
    let query = analytics::Query {
        sql: sql.into(),
        nodes: None,
        selection: None,
        parameters: BTreeMap::new(),
        limits: analytics::Limits::default(),
    };
    store
        .analyze(identity, std::slice::from_ref(&identity.node_id), &query)
        .await
        .unwrap()
        .rows
}

fn topic(phrase: &str) -> Fact {
    Fact {
        claim: Claim::Topic {
            phrase: phrase.into(),
        },
        statement: "The chat was about this.".into(),
        message_id: "ask".into(),
        quote: "settings".into(),
        sources: vec!["ask#0".into()],
    }
}

fn row(id: &str, level: i16, parent: Option<&str>, title: Option<&str>, from: &[&str]) -> TopicRow {
    TopicRow {
        id: id.into(),
        level,
        parent_id: parent.map(str::to_owned),
        title: title.map(str::to_owned),
        description: title.map(|title| format!("Chats about {title}.")),
        centroid: vec![1.0, 0.0, 0.0],
        named_from: from.iter().map(|chat| (*chat).to_owned()).collect(),
        written_at: 1,
    }
}

fn key(identity: &Identity, chat: &str, phrase: &str) -> PhraseKey {
    PhraseKey {
        node_id: identity.node_id.clone(),
        chat_id: chat.into(),
        phrase: phrase.into(),
    }
}

async fn coverage(store: &HistoryStore, identity: &Identity) -> Vec<Vec<Scalar>> {
    rows(
        store,
        identity,
        "SELECT chat_id,state FROM coverage WHERE field='topic_hierarchy' ORDER BY chat_id",
    )
    .await
}

const BASE: &str = "0000000000000001";
const OTHER: &str = "0000000000000002";
const TOP: &str = "00000000000000ff";

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
#[expect(
    clippy::too_many_lines,
    reason = "one group's topics through their whole life, in order"
)]
async fn postgres_topics_are_placed_read_scoped_and_forgotten() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "topical");
    store.admit(&identity).await.unwrap();
    let group = identity.group_id.clone();
    let mut ask = message("ask", 0, Role::User);
    ask.projection = "make the settings page quieter".into();
    for id in ["chat", "other"] {
        let mut record = chat();
        record.id = id.into();
        let mut asked = ask.clone();
        asked.chat_id = id.into();
        asked.id = format!("ask-{id}");
        let mut transaction = store.write(&identity).await.unwrap();
        replace_chat(&mut transaction, &identity, &record, &[asked])
            .await
            .unwrap();
        transaction.commit().await.unwrap();
    }
    sqlx::query("UPDATE mash.chats SET fingerprint='first' WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&store.pool)
        .await
        .unwrap();
    let facts = [topic("dashboard settings page"), topic("delta ingestion")];
    assert!(
        store
            .keep_annotation(&identity, kept("chat", &facts))
            .await
            .unwrap()
    );
    let other_facts = [topic("dashboard settings page"), topic("fleet deploys")];
    assert!(
        store
            .keep_annotation(&identity, kept("other", &other_facts))
            .await
            .unwrap()
    );

    let wanted = store
        .wanted_topic_phrases(&group, TopicKind::Topic)
        .await
        .unwrap();
    assert_eq!(
        wanted,
        [
            key(&identity, "chat", "dashboard settings page"),
            key(&identity, "chat", "delta ingestion"),
            key(&identity, "other", "dashboard settings page"),
            key(&identity, "other", "fleet deploys"),
        ]
    );
    assert_eq!(
        coverage(&store, &identity).await,
        [
            vec![text("chat"), text("stale")],
            vec![text("other"), text("stale")]
        ]
    );

    // Three phrases arrive, one of them placed; a phrase of a chat that is
    // not in history is not added.
    let new = |chat: &str, phrase: &str, placed: Option<&str>| NewPhrase {
        key: key(&identity, chat, phrase),
        vector: vec![1.0, 0.0, 0.0],
        placed: placed.map(|topic| (topic.to_owned(), 0.9)),
    };
    let added = store
        .sync_topic_phrases(
            &group,
            TopicKind::Topic,
            "recipe",
            &[],
            &[
                new("chat", "dashboard settings page", None),
                new("chat", "delta ingestion", None),
                new("other", "fleet deploys", None),
                new("gone", "anything", None),
            ],
        )
        .await
        .unwrap();
    assert_eq!(added, 3);
    let hierarchy = HierarchyRow {
        version: 1,
        recipe: "recipe".into(),
        parameters: "p".repeat(64),
        prompt_digest: "d".repeat(64),
        model: "fixture/model".into(),
        run_id: Some("run".into()),
        built_at: 5,
        built_phrases: 3,
        input_tokens: 10,
        output_tokens: 5,
    };
    let chat_key_of = |chat: &str| chat_key(&identity.node_id, chat);
    store
        .replace_topics(
            &group,
            TopicKind::Topic,
            &hierarchy,
            &[
                row(
                    TOP,
                    1,
                    None,
                    Some("Mash dashboard"),
                    &[&chat_key_of("chat"), &chat_key_of("other")],
                ),
                row(
                    BASE,
                    0,
                    Some(TOP),
                    Some("Settings page"),
                    &[&chat_key_of("chat")],
                ),
                row(OTHER, 0, Some(TOP), Some("Fleet"), &[&chat_key_of("other")]),
            ],
            &[
                (
                    key(&identity, "chat", "dashboard settings page"),
                    BASE.into(),
                    0.8,
                ),
                (key(&identity, "chat", "delta ingestion"), BASE.into(), 0.7),
                (key(&identity, "other", "fleet deploys"), OTHER.into(), 0.9),
            ],
        )
        .await
        .unwrap();
    // The other chat's settings phrase joins later, placed as it arrives.
    store
        .sync_topic_phrases(
            &group,
            TopicKind::Topic,
            "recipe",
            &[],
            &[new("other", "dashboard settings page", Some(BASE))],
        )
        .await
        .unwrap();
    let stored = store
        .stored_topics(&group, TopicKind::Topic, true)
        .await
        .unwrap();
    assert_eq!(stored.hierarchy, Some(hierarchy));
    assert_eq!(stored.topics.len(), 3);
    assert_eq!(stored.phrases.len(), 4);
    assert!(
        stored
            .phrases
            .iter()
            .all(|phrase| phrase.topic_id.is_some())
    );
    assert_eq!(
        coverage(&store, &identity).await,
        [
            vec![text("chat"), text("current")],
            vec![text("other"), text("current")]
        ]
    );

    assert_eq!(
        rows(
            &store,
            &identity,
            "SELECT title,level,top,chats,phrases FROM topics ORDER BY level DESC,title"
        )
        .await,
        [
            vec![
                text("Mash dashboard"),
                Scalar::Integer(1),
                Scalar::Boolean(true),
                Scalar::Integer(2),
                Scalar::Integer(4)
            ],
            vec![
                text("Fleet"),
                Scalar::Integer(0),
                Scalar::Boolean(false),
                Scalar::Integer(1),
                Scalar::Integer(1)
            ],
            vec![
                text("Settings page"),
                Scalar::Integer(0),
                Scalar::Boolean(false),
                Scalar::Integer(2),
                Scalar::Integer(3)
            ],
        ]
    );
    let counted: builder::Request = serde_json::from_value(serde_json::json!({
        "version": 1, "measures": [{"name": "topic_chats"}], "group_by": ["topic"],
        "filter": {"field": "topic_level", "op": "eq", "value": 0}, "order_by": [{"field": "topic"}]
    }))
    .unwrap();
    let compiled = builder::compile(&counted).unwrap().query;
    let counted = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &compiled,
        )
        .await
        .unwrap();
    assert_eq!(
        counted.rows,
        [
            vec![text("Fleet"), Scalar::Integer(1)],
            vec![text("Settings page"), Scalar::Integer(2)]
        ]
    );
    assert!(
        counted
            .provenance
            .coverage
            .iter()
            .any(|field| field.field == "topic_hierarchy")
    );
    let mut narrowed = analytics::Query {
        sql: "SELECT id FROM chats ORDER BY id".into(),
        nodes: None,
        selection: Some(analytics::QueryScope {
            topics: Some(vec![OTHER.into()]),
            ..analytics::QueryScope::default()
        }),
        parameters: BTreeMap::new(),
        limits: analytics::Limits::default(),
    };
    let selected = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &narrowed,
        )
        .await
        .unwrap();
    assert_eq!(selected.rows, [vec![text("other")]]);
    narrowed.selection = Some(analytics::QueryScope {
        topics: Some(vec![TOP.into()]),
        ..analytics::QueryScope::default()
    });
    narrowed.sql = "SELECT title,chats FROM topics WHERE level=0 ORDER BY title".into();
    let selected = store
        .analyze(
            &identity,
            std::slice::from_ref(&identity.node_id),
            &narrowed,
        )
        .await
        .unwrap();
    assert_eq!(
        selected.rows,
        [
            vec![text("Fleet"), Scalar::Integer(1)],
            vec![text("Settings page"), Scalar::Integer(2)]
        ]
    );

    // A removed phrase leaves its chat's other phrases placed.
    store
        .sync_topic_phrases(
            &group,
            TopicKind::Topic,
            "recipe",
            &[key(&identity, "chat", "delta ingestion")],
            &[],
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .stored_topics(&group, TopicKind::Topic, true)
            .await
            .unwrap()
            .phrases
            .len(),
        3
    );

    // Forgetting a chat deletes its phrases and clears every name its
    // phrases were shown to; a name written meanwhile is cleared too.
    store.forget(&identity, "chat").await.unwrap();
    let stored = store
        .stored_topics(&group, TopicKind::Topic, true)
        .await
        .unwrap();
    assert!(
        stored
            .phrases
            .iter()
            .all(|phrase| phrase.chat_id == "other")
    );
    let named: Vec<(&str, Option<&str>)> = stored
        .topics
        .iter()
        .map(|topic| (topic.id.as_str(), topic.title.as_deref()))
        .collect();
    assert_eq!(named, [(BASE, None), (OTHER, Some("Fleet")), (TOP, None)]);
    let written = store
        .name_topics(
            &group,
            &[
                TopicName {
                    id: BASE.into(),
                    title: "Settings".into(),
                    description: "Chats about settings.".into(),
                    named_from: vec![chat_key_of("chat")],
                },
                TopicName {
                    id: TOP.into(),
                    title: "Dashboard".into(),
                    description: "Chats about the dashboard.".into(),
                    named_from: vec![chat_key_of("other")],
                },
            ],
        )
        .await
        .unwrap();
    assert_eq!(written, 2);
    let titles: Vec<Option<String>> = store
        .stored_topics(&group, TopicKind::Topic, true)
        .await
        .unwrap()
        .topics
        .into_iter()
        .map(|topic| topic.title)
        .collect();
    assert_eq!(
        titles,
        [None, Some("Fleet".into()), Some("Dashboard".into())]
    );
    assert_eq!(
        coverage(&store, &identity).await,
        [vec![text("other"), text("current")]]
    );
}

mod graph;
mod graph_volume;
mod subjects;

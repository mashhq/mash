use super::*;
use crate::test_support::{Service, client};
use mash_history::history::{DialogueMember, TopicRow};

mod capacity;
mod corpus;
mod equivalence;
mod scaled;

fn chat(id: &str, text: &str) -> mash_ingest::Chat {
    mash_ingest::Chat {
        id: id.into(),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file(id),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some(format!("Chat {id}")),
        created_at: None,
        updated_at: None,
        messages: vec![mash_ingest::NormalizedMessage {
            source: None,
            id: format!("{id}-prompt"),
            ordinal: 0,
            context: mash_model::message_context::MessageContext::Root,
            role: mash_model::role::Role::User,
            content: text.into(),
            dialogue_text: None,
            created_at: Some(1000),
            attachments: Vec::new(),
            tools: mash_model::tools::Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }]
        .into(),
    }
}

pub(crate) async fn publish(fixture: &Service) {
    publish_recipe(fixture, &crate::topics::maintenance::recipe()).await;
}

async fn publish_recipe(fixture: &Service, recipe: &str) {
    let history = fixture.store.history();
    let snapshot = history
        .dialogue_topics_snapshot(
            &fixture.identity.group_id,
            std::slice::from_ref(&fixture.identity.node_id),
            recipe,
        )
        .await
        .unwrap();
    let members: Vec<DialogueMember> = snapshot
        .inputs
        .into_iter()
        .map(|mut input| {
            input.vector = if input.chat_id == "visible" {
                vec![1.0, 0.0]
            } else {
                vec![0.0, 1.0]
            };
            let terms = input
                .text
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            DialogueMember {
                input,
                topic_id: Some("0000000000000001".into()),
                similarity: Some(1.0),
                terms,
            }
        })
        .collect();
    let topic = TopicRow {
        id: "0000000000000001".into(),
        level: 0,
        parent_id: None,
        title: Some("excludedsecret".into()),
        description: Some("Dialogue about excludedsecret.".into()),
        centroid: vec![0.707, 0.707],
        named_from: members
            .iter()
            .map(|member| format!("{}\u{1f}{}", member.input.node_id, member.input.chat_id))
            .collect(),
        written_at: 1,
    };
    assert!(
        history
            .publish_dialogue_topics(
                &fixture.identity.group_id,
                &snapshot.certificate,
                &[topic],
                &members,
                &[],
                1
            )
            .await
            .unwrap()
    );
}

async fn read(
    fixture: &Service,
    query: &stored_topics::Query,
    protocol: u32,
) -> stored_topics::Result {
    let started = std::time::Instant::now();
    let response = client()
        .post(format!("{}/v1/analytics/topics", fixture.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .header(
            mash_model::service_protocol::PROTOCOL_HEADER,
            protocol.to_string(),
        )
        .json(query)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let headers_us = started.elapsed().as_micros();
    let body = response.bytes().await.unwrap();
    let body_us = started.elapsed().as_micros();
    assert_eq!(
        status,
        reqwest::StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let decoded = serde_json::from_slice(&body).unwrap();
    println!(
        "stored_topic_http protocol={protocol} status={status} headers_us={headers_us} body_complete_us={body_us} decoded_total_us={} bytes={}",
        started.elapsed().as_micros(),
        body.len()
    );
    decoded
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn stored_topics_http_reads_real_scoped_hierarchy_without_models_or_runtime_and_forget_clears_evidence()
 {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Service::start(directory.path()).await;
    fixture
        .seed(&chat("visible", "postgres migration database"))
        .await;
    fixture
        .seed(&chat("excluded", "excludedsecret confidential"))
        .await;
    publish(&fixture).await;
    let source = fixture
        .store
        .history()
        .dialogue_topics_snapshot(
            &fixture.identity.group_id,
            std::slice::from_ref(&fixture.identity.node_id),
            &crate::topics::maintenance::recipe(),
        )
        .await
        .unwrap()
        .certificate
        .sources[0]
        .source_id
        .clone()
        .unwrap();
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
    for protocol in [
        mash_model::service_protocol::PROTOCOL,
        mash_model::service_protocol::OLDEST_CLIENT,
    ] {
        let result = read(&fixture, &query, protocol).await;
        assert_eq!(result.freshness, Freshness::Current);
        assert!(matches!(result.embeddings, Embeddings::Unavailable { .. }));
        assert_eq!(result.coverage.selected_turns, 1);
        assert_eq!(result.coverage.processed_turns, 1);
        assert_eq!(result.topics[0].centroid, vec![1.0, 0.0]);
        assert!(
            !result.topics[0]
                .title
                .as_ref()
                .unwrap()
                .contains("excludedsecret")
        );
        assert_eq!(result.members[0].title, "Chat visible");
        assert_eq!(result.members[0].timestamp, Some(1000));
        assert_eq!(result.members[0].message_ids, vec!["visible-prompt"]);
    }
    fixture
        .seed(&chat("new", "new canonical source revision"))
        .await;
    assert_eq!(
        read(&fixture, &query, mash_model::service_protocol::PROTOCOL)
            .await
            .freshness,
        Freshness::Stale
    );
    publish_recipe(&fixture, "unsupported-masking-recipe").await;
    let incompatible = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
    assert_eq!(incompatible.freshness, Freshness::Stale);
    assert_eq!(incompatible.coverage.selected_turns, 1);
    assert_eq!(incompatible.coverage.processed_turns, 0);
    assert!(incompatible.members.is_empty());
    assert!(incompatible.topics.is_empty());
    assert!(incompatible.methods.keywords.is_none());
    fixture
        .store
        .forget(
            &fixture.identity,
            mash_protocol::shared::protocol::Forget {
                id: "visible".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    let forgotten = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
    assert!(forgotten.members.is_empty());
    assert!(forgotten.topics.is_empty());
    assert_eq!(forgotten.coverage.selected_turns, 0);
    fixture.cleanup().await;
}

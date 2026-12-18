//! Scaled restricted reads with deliberately synthetic vectors, no model work.
use super::{DialogueMember, Service, TopicRow, analytics, client, corpus, read};
use mash_protocol::insights::stored_topics::{self, Freshness};

const FIRST: &str = "0000000000000001";
const SECOND: &str = "0000000000000002";
const PARENT: &str = "0000000000000003";

async fn publish(fixture: &Service) -> String {
    let history = fixture.store.history();
    let snapshot = history
        .dialogue_topics_snapshot(
            &fixture.identity.group_id,
            std::slice::from_ref(&fixture.identity.node_id),
            &crate::topics::maintenance::recipe(),
        )
        .await
        .unwrap();
    assert_eq!(snapshot.inputs.len(), 1000);
    assert!(snapshot.inputs.iter().all(|input| input.text.len() == 2048));
    let source = snapshot.certificate.sources[0].source_id.clone().unwrap();
    let members = snapshot
        .inputs
        .into_iter()
        .map(|mut input| {
            let first = input.chat_id.as_str() < "scaled-20";
            input.vector = vec![0.0; 384];
            input.vector[usize::from(!first)] = 1.0;
            // These are invented fixture terms and vectors, not model output.
            let terms = input
                .text
                .split_whitespace()
                .map(str::to_lowercase)
                .collect();
            DialogueMember {
                input,
                topic_id: Some(if first { FIRST } else { SECOND }.into()),
                similarity: Some(1.0),
                terms,
            }
        })
        .collect::<Vec<_>>();
    let sources = members
        .iter()
        .map(|member| format!("{}\u{1f}{}", member.input.node_id, member.input.chat_id))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let topics = [FIRST, SECOND, PARENT].map(|id| {
        let mut centroid = vec![0.0; 384];
        if id == PARENT {
            centroid[0] = std::f32::consts::FRAC_1_SQRT_2;
            centroid[1] = std::f32::consts::FRAC_1_SQRT_2;
        } else {
            centroid[usize::from(id == SECOND)] = 1.0;
        }
        TopicRow {
            id: id.into(),
            level: i16::from(id == PARENT),
            parent_id: (id != PARENT).then(|| PARENT.into()),
            title: Some("excludedsecret global title".into()),
            description: Some("Stored name must not enter selected labels.".into()),
            centroid,
            named_from: sources.clone(),
            written_at: 1,
        }
    });
    assert!(
        history
            .publish_dialogue_topics(
                &fixture.identity.group_id,
                &snapshot.certificate,
                &topics,
                &members,
                &[],
                1
            )
            .await
            .unwrap()
    );
    source
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires own disposable PostgreSQL/Qdrant; model-free 1000-turn SQL regression"]
#[expect(
    clippy::too_many_lines,
    reason = "one isolated scaled HTTP journey checks plan, whole-turn evidence, ancestors and actual forget"
)]
async fn stored_topics_http_1000_turns_preserves_ancestors_scope_and_forget_without_models() {
    let directory = tempfile::tempdir().unwrap();
    let fixture = Service::start(directory.path()).await;
    assert!(fixture.store.embedding().0.is_none());
    for index in 0..40 {
        fixture.seed(&corpus::chat(index)).await;
    }
    let source = publish(&fixture).await;
    let all_query = stored_topics::Query::default();
    let plan = fixture
        .store
        .history()
        .selected_dialogue_topics_plan(
            &fixture.identity,
            std::slice::from_ref(&fixture.identity.node_id),
            &analytics::SourceQuery {
                nodes: None,
                selection: Some(analytics::Selection {
                    text: Some(analytics::Text::Dialogue),
                    ..Default::default()
                }),
            },
        )
        .await
        .unwrap();
    if let Some(artifact) = std::env::var_os("MASH_TOPIC_SQL_ARTIFACT") {
        std::fs::write(
            std::path::PathBuf::from(artifact).join("selected-metadata-plan.json"),
            serde_json::to_vec_pretty(&plan).unwrap(),
        )
        .unwrap();
    }
    let all = read(&fixture, &all_query, mash_model::service_protocol::PROTOCOL).await;
    assert_eq!(all.freshness, Freshness::Current);
    assert_eq!(all.generation, 1);
    assert_eq!(all.coverage.processed_turns, 1000);
    assert_eq!(all.coverage.selected_turns, 1000);
    assert_eq!(all.members.len(), 1000);
    assert_eq!(all.topics.len(), 3);
    assert_eq!(
        all.topics
            .iter()
            .find(|topic| topic.id == PARENT)
            .unwrap()
            .turns,
        1000
    );

    let mut query = stored_topics::Query {
        nodes: None,
        selection: analytics::QueryScope {
            chats: Some(vec![analytics::ChatRef {
                source_id: source.clone(),
                chat_id: "scaled-00".into(),
            }]),
            ..Default::default()
        },
    };
    let selected = read(
        &fixture,
        &query,
        mash_model::service_protocol::OLDEST_CLIENT,
    )
    .await;
    assert_eq!(selected.coverage.processed_turns, 25);
    assert_eq!(selected.members.len(), 25);
    assert_eq!(selected.topics.len(), 2);
    for topic in &selected.topics {
        assert_eq!(topic.turns, 25);
        assert_eq!(topic.chats, 1);
        assert_eq!(topic.centroid.len(), 384);
        assert_eq!(topic.centroid[0], 1.0);
        assert!(topic.centroid[1..].iter().all(|value| *value == 0.0));
        assert!(!topic.title.as_ref().unwrap().contains("excludedsecret"));
        assert!(!topic.title.as_ref().unwrap().contains("browser"));
    }
    assert!(
        selected
            .members
            .iter()
            .all(|member| member.chat_id == "scaled-00"
                && member.source_id == source
                && member.message_ids.len() == 2)
    );
    // Selecting only the assistant half cannot borrow the excluded user half.
    query.selection.start = Some(corpus::START + 1000);
    query.selection.end = Some(corpus::START + 2000);
    let partial = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
    assert_eq!(partial.coverage.selected_turns, 1);
    assert_eq!(partial.coverage.processed_turns, 0);
    assert!(partial.members.is_empty());
    assert!(partial.topics.is_empty());
    query.selection.start = None;
    query.selection.end = None;
    let chats = query.selection.chats.take();
    query.selection.turns = Some(vec![analytics::TurnRef {
        source_id: source,
        chat_id: "scaled-00".into(),
        turn_id: selected.members[0].turn_id.clone(),
    }]);
    let turn = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
    assert_eq!(turn.members.len(), 1);
    assert_eq!(turn.members[0].message_ids, selected.members[0].message_ids);
    query.selection.turns = None;
    query.selection.chats = chats;
    let response = client()
        .post(format!("{}/v1/forget", fixture.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .json(&mash_protocol::shared::protocol::Forget {
            id: "scaled-00".into(),
            node_id: None,
        })
        .send()
        .await
        .unwrap();
    assert!(
        response.status().is_success(),
        "{}",
        response.text().await.unwrap()
    );
    let forgotten = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
    assert_eq!(forgotten.coverage.selected_turns, 0);
    assert!(forgotten.members.is_empty());
    assert!(forgotten.topics.is_empty());
    fixture.cleanup().await;
}

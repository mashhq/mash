//! Bounded model-free serving shapes, never a clustering/model quality trial.
use super::{Service, analytics, client, read};
use mash_protocol::insights::stored_topics::{self, Freshness};
use std::time::Instant;

mod corpus;
mod preflight;
mod publish;

async fn plans(fixture: &Service, artifact: &std::path::Path) {
    let request = analytics::SourceQuery {
        nodes: None,
        selection: Some(analytics::Selection {
            text: Some(analytics::Text::Dialogue),
            ..Default::default()
        }),
    };
    for analyze in [false, true] {
        let started = Instant::now();
        let history = fixture.store.history();
        let allowed = std::slice::from_ref(&fixture.identity.node_id);
        let result = if analyze {
            history
                .selected_dialogue_topics_plan(&fixture.identity, allowed, &request)
                .await
        } else {
            history
                .selected_dialogue_topics_estimate(&fixture.identity, allowed, &request)
                .await
        };
        println!(
            "capacity plan analyze={analyze} elapsed_ms={} success={}",
            started.elapsed().as_millis(),
            result.is_ok()
        );
        let value = match &result {
            Ok(value) => value.clone(),
            Err(error) => serde_json::to_value(&error.error).unwrap(),
        };
        std::fs::write(
            artifact.join(if analyze {
                "analyzed.json"
            } else {
                "estimated.json"
            }),
            serde_json::to_vec_pretty(&value).unwrap(),
        )
        .unwrap();
        result.unwrap(); // First failed shape stops; never continue with relaxed limits.
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "explicit model-free capacity acceptance in own disposable backends"]
#[expect(
    clippy::too_many_lines,
    reason = "one scoped serving and forget journey for each bounded synthetic shape"
)]
async fn stored_topics_capacity_shapes_without_models() {
    // Review the actual first shape before authorizing a larger fixture.
    const SHAPES: &[(usize, usize)] = &[(5000, 40)];
    assert_eq!(std::env::var("MASH_TOPIC_CAPACITY").unwrap(), "bounded");
    assert!(std::env::var_os("MASH_TEST_MODELS_DIR").is_none());
    let root = std::path::PathBuf::from(std::env::var_os("MASH_TOPIC_SQL_ARTIFACT").unwrap());
    preflight::verify().await;
    if std::env::var_os("MASH_TOPIC_CAPACITY_PREFLIGHT_ONLY").is_some() {
        return;
    }
    for &(turns, chats) in SHAPES {
        let artifact = root.join(format!("turns-{turns}-chats-{chats}"));
        std::fs::create_dir(&artifact).unwrap();
        let start = Instant::now();
        println!("capacity begin turns={turns} chats={chats} model_calls=0");
        let directory = tempfile::tempdir().unwrap();
        let fixture = Service::start(directory.path()).await;
        assert!(fixture.store.embedding().0.is_none());
        for index in 0..chats {
            fixture.seed(&corpus::chat(index, chats, turns)).await;
        }
        println!("capacity seeded elapsed_ms={}", start.elapsed().as_millis());
        let source = publish::publish(&fixture, turns).await;
        if std::env::var_os("MASH_TOPIC_CAPACITY_ANALYZE_DIAGNOSTIC").is_some() {
            let statistics = fixture
                .store
                .history()
                .analyze_dialogue_selection_fixture()
                .await
                .unwrap();
            std::fs::write(
                artifact.join("statistics.json"),
                serde_json::to_vec_pretty(&statistics).unwrap(),
            )
            .unwrap();
        }
        plans(&fixture, &artifact).await;
        preflight::assert_identity_plan(&artifact);
        let all = read(
            &fixture,
            &stored_topics::Query::default(),
            mash_model::service_protocol::PROTOCOL,
        )
        .await;
        assert_eq!(all.freshness, Freshness::Current);
        assert_eq!(all.generation, 1);
        assert_eq!(all.coverage.processed_turns, u64::try_from(turns).unwrap());
        assert_eq!(all.members.len(), turns);
        assert_eq!(all.topics.len(), 9);
        let mut query = stored_topics::Query {
            nodes: None,
            selection: analytics::QueryScope {
                chats: Some(vec![analytics::ChatRef {
                    source_id: source.clone(),
                    chat_id: "capacity-0000".into(),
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
        assert_eq!(selected.members.len(), turns.div_ceil(chats));
        assert_eq!(selected.topics.len(), 2);
        assert!(
            selected
                .topics
                .iter()
                .all(|topic| topic.centroid.len() == 384
                    && (topic.centroid[0] - 1.0).abs() < 0.000_001
                    && topic.centroid[1..].iter().all(|value| *value == 0.0)
                    && !topic.title.as_ref().unwrap().contains("excludedsecret"))
        );
        assert!(
            selected
                .members
                .iter()
                .all(|member| member.source_id == source
                    && member.chat_id == "capacity-0000"
                    && !member.message_ids.is_empty())
        );
        let target = selected
            .members
            .iter()
            .find(|member| member.message_ids.len() >= 2)
            .unwrap();
        let global = target.message_ids[0][1..17].parse::<i64>().unwrap();
        query.selection.start = Some(corpus::START + global * 1000 + 1);
        query.selection.end = Some(corpus::START + global * 1000 + 2);
        let partial = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
        assert_eq!(partial.coverage.selected_turns, 1);
        assert_eq!(partial.coverage.processed_turns, 0);
        assert!(partial.members.is_empty() && partial.topics.is_empty());
        query.selection.start = None;
        query.selection.end = None;
        let chats_selection = query.selection.chats.take();
        query.selection.turns = Some(vec![analytics::TurnRef {
            source_id: source,
            chat_id: "capacity-0000".into(),
            turn_id: target.turn_id.clone(),
        }]);
        let turn = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
        assert_eq!(turn.members.len(), 1);
        assert_eq!(turn.members[0].message_ids, target.message_ids);
        query.selection.turns = None;
        query.selection.chats = chats_selection;
        let forgotten = client()
            .post(format!("{}/v1/forget", fixture.url))
            .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
            .json(&mash_protocol::shared::protocol::Forget {
                id: "capacity-0000".into(),
                node_id: None,
            })
            .send()
            .await
            .unwrap();
        assert!(
            forgotten.status().is_success(),
            "{}",
            forgotten.text().await.unwrap()
        );
        let after = read(&fixture, &query, mash_model::service_protocol::PROTOCOL).await;
        assert_eq!(after.coverage.selected_turns, 0);
        assert!(after.members.is_empty() && after.topics.is_empty());
        fixture.cleanup().await;
        println!(
            "capacity complete turns={turns} chats={chats} elapsed_ms={}",
            start.elapsed().as_millis()
        );
    }
}

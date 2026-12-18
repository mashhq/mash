//! Actual canonical history to fitted topics and charts, with no Python worker.
use super::*;
use mash_protocol::insights::analysis_result::Result as AnalysisResult;

pub(super) fn chat(index: usize, content: &str) -> mash_ingest::Chat {
    mash_ingest::Chat {
        id: format!("native-topic-{index}"),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file(format!("native-topic-fixture-{index}")),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some(format!("Synthetic topic {index}")),
        created_at: None,
        updated_at: None,
        messages: vec![mash_ingest::NormalizedMessage {
            source: None,
            id: format!("native-topic-prompt-{index}"),
            ordinal: 0,
            context: mash_model::message_context::MessageContext::Root,
            role: mash_model::role::Role::User,
            content: content.into(),
            dialogue_text: None,
            created_at: Some(1_700_000_000_000),
            attachments: Vec::new(),
            tools: mash_model::tools::Activity::default(),
            origin: mash_model::message_origin::MessageOrigin::Person,
        }]
        .into(),
    }
}

fn request(algorithm: &str) -> serde_json::Value {
    serde_json::json!({"operation":"analysis","request":{
        "action":"topics","topic_count":2,
        "controls":{"topic_algorithm":algorithm},
        "timeline":{"interval":"day"}
    }})
}

pub(super) async fn legacy_dataset(server: &Served, protocol: u32) -> Option<serde_json::Value> {
    if protocol != mash_model::service_protocol::OLDEST_CLIENT {
        return None;
    }
    Some(
        client()
            .post(server.url.replace("/runtime", "/source"))
            .bearer_auth("fixture-token")
            .header(
                mash_model::service_protocol::PROTOCOL_HEADER,
                protocol.to_string(),
            )
            .timeout(Duration::from_secs(30))
            .json(&serde_json::json!({"nodes":null,"selection":null}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap(),
    )
}

async fn journey(protocol: u32) {
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(directory.path()).await;
    for (index, content) in [
        "apple orchard harvest fruit trees ripe apples",
        "orchard trees fruit harvest inspect ripe apples",
        "apple fruit orchard harvest trees planted",
        "database query transaction sql index planner",
        "sql query database transaction optimize index",
        "database sql planner query inspect transaction",
    ]
    .into_iter()
    .enumerate()
    {
        fixture.seed(&chat(index, content)).await;
    }
    let mut application = app(None);
    application.store = fixture.store.clone();
    application.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    let server = serve(application, Probe::default()).await;
    let legacy_dataset = legacy_dataset(&server, protocol).await;
    let mut previous_run = None;
    for algorithm in ["nmf", "lda"] {
        let mut body = request(algorithm);
        if let Some(dataset) = &legacy_dataset {
            body["dataset"] = dataset.clone();
        }
        let response = client()
            .post(&server.url)
            .bearer_auth("fixture-token")
            .header(
                mash_model::service_protocol::PROTOCOL_HEADER,
                protocol.to_string(),
            )
            .timeout(Duration::from_secs(30))
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.bytes().await.unwrap();
        let result: AnalysisResult = mash_protocol::insights::answer(&bytes, None)
            .unwrap_or_else(|error| panic!("{algorithm}: {error:?}"));
        let AnalysisResult::Topics {
            run_id,
            topics,
            units,
            topic_weights,
            coverage,
            provenance,
            charts,
            phases,
            ..
        } = result
        else {
            panic!("expected a fitted topic result")
        };
        assert_eq!(run_id.len(), 32);
        assert!(run_id.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(previous_run.as_ref(), Some(&run_id));
        previous_run = Some(run_id.clone());
        assert_eq!(provenance.run_id, run_id);
        assert!(provenance.executed_at.parse::<jiff::Timestamp>().is_ok());
        assert!(provenance.algorithm.starts_with("mash-rust-topic-v1;"));
        assert!(!provenance.software.contains_key("scikit-learn"));
        assert_ne!(provenance.source_revision, "");
        assert!(!provenance.sources.is_empty());
        assert_eq!(topics.len(), 2);
        assert_eq!(units.len(), 6);
        assert_eq!(coverage.analysed_units, 6);
        assert_eq!(topic_weights.len(), 2);
        for topic in &topics {
            assert!(!topic.terms.is_empty());
            assert!(!topic.representative_units.is_empty());
            let values = &topic_weights[&topic.id];
            assert_eq!(values.len(), 6);
            assert!(
                values
                    .iter()
                    .all(|value| value.is_finite() && *value >= 0.0)
            );
            assert!(charts.contains_key(&format!("wordcloud:{}", topic.id)));
        }
        assert!(charts.contains_key("summary"));
        assert!(charts.contains_key("timeline"));
        assert!(charts.contains_key("phases"));
        assert!(!phases.unwrap().phases.is_empty());
    }
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_topics_current_client_fits_and_presents_without_python() {
    journey(mash_model::service_protocol::PROTOCOL).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_topics_previous_client_fits_and_presents_without_python() {
    journey(mash_model::service_protocol::OLDEST_CLIENT).await;
}

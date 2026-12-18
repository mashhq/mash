//! Genuine canonical supplied-category fits and rejection boundaries, without Python.
use super::*;
use mash_protocol::insights::{
    analysis::{EmbeddingBatch, EmbeddingVector},
    analysis_result::Result as AnalysisResult,
};

fn chat(index: usize, content: &str) -> mash_ingest::Chat {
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

async fn legacy_dataset(server: &Served, protocol: u32) -> Option<serde_json::Value> {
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

fn application(fixture: &crate::test_support::Service) -> App {
    let mut application = app();
    application.store = fixture.store.clone();
    application.nodes = crate::roster::Nodes::fixed(std::collections::HashMap::from([(
        blake3::hash(b"fixture-token"),
        fixture.identity.clone(),
    )]));
    application
}

async fn seeded() -> (tempfile::TempDir, crate::test_support::Service) {
    let directory = tempfile::tempdir().unwrap();
    let fixture = crate::test_support::Service::start(directory.path()).await;
    for (index, content) in [
        "apple orchard harvest fruit trees ripe apples",
        "orchard trees fruit harvest inspect ripe apples",
        "database query transaction sql index planner",
        "sql query database transaction optimize index",
    ]
    .into_iter()
    .enumerate()
    {
        fixture.seed(&chat(index, content)).await;
    }
    (directory, fixture)
}

async fn bytes(server: &Served, protocol: u32, body: &serde_json::Value) -> Vec<u8> {
    let response = client()
        .post(&server.url)
        .bearer_auth("fixture-token")
        .header(
            mash_model::service_protocol::PROTOCOL_HEADER,
            protocol.to_string(),
        )
        .timeout(Duration::from_secs(30))
        .json(body)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.bytes().await.unwrap().to_vec()
}

async fn request(server: &Served, protocol: u32, focused: bool) -> serde_json::Value {
    let mut body = serde_json::json!({"operation":"analysis","request":{
        "action":"prepare","topic_count":"auto","controls":{"topic_algorithm":"bertopic",
            "categories":[
                {"id":"fruit","name":"Fruit","description":"orchard"},
                {"id":"sql","name":"SQL","description":"database"},
                {"id":"unused","name":"Unused","description":"unrelated"}
            ]}
    }});
    if focused {
        body["request"]["controls"]["focus"] =
            serde_json::json!({"description":"orchard","min_similarity":0.9});
    }
    if let Some(dataset) = legacy_dataset(server, protocol).await {
        body["dataset"] = dataset;
    }
    let prepared: AnalysisResult =
        mash_protocol::insights::answer(&bytes(server, protocol, &body).await, None).unwrap();
    let AnalysisResult::Prepare {
        units, guidance, ..
    } = prepared
    else {
        panic!("prepare result")
    };
    let mut vectors: Vec<_> = units
        .iter()
        .map(|unit| EmbeddingVector {
            fingerprint: unit.fingerprint.clone(),
            values: if unit.content.contains("orchard") {
                vec![1.0, 0.0]
            } else {
                vec![0.0, 1.0]
            },
        })
        .collect();
    vectors.extend(guidance.into_iter().map(|item| EmbeddingVector {
        fingerprint: item.fingerprint,
        values: match item.key.as_str() {
            "category:fruit:description" | "focus" => vec![1.0, 0.0],
            "category:sql:description" => vec![0.0, 1.0],
            "category:unused:description" => vec![-1.0, 0.0],
            other => panic!("unexpected guidance {other}"),
        },
    }));
    body["embedding_batch"] = serde_json::to_value(EmbeddingBatch {
        vectors,
        recipe: "synthetic-category-recipe".into(),
        model: "synthetic-category-model".into(),
        device: "cpu".into(),
        dimensions: 2,
    })
    .unwrap();
    body["request"]["action"] = serde_json::json!("topics");
    body["request"]["timeline"] = serde_json::json!({"interval":"day"});
    body
}

async fn journey(protocol: u32) {
    let (_directory, fixture) = seeded().await;
    let server = serve(application(&fixture), Probe::default()).await;
    for focused in [false, true] {
        let body = request(&server, protocol, focused).await;
        let result: AnalysisResult =
            mash_protocol::insights::answer(&bytes(&server, protocol, &body).await, None).unwrap();
        let AnalysisResult::Topics {
            topics,
            units,
            topic_weights,
            provenance,
            coverage,
            focus_excluded,
            charts,
            ..
        } = result
        else {
            panic!("category result")
        };
        assert_eq!(topics.len(), 3);
        assert_eq!(units.len(), if focused { 2 } else { 4 });
        assert_eq!(coverage.analysed_units, if focused { 2 } else { 4 });
        assert_eq!(focus_excluded.len(), if focused { 2 } else { 0 });
        assert_eq!(topics[0].signature.as_deref(), Some("category:fruit"));
        assert_eq!(topics[1].signature.as_deref(), Some("category:sql"));
        assert_eq!(topics[2].signature.as_deref(), Some("category:unused"));
        assert_eq!(topics[2].matched_units, Some(0));
        assert!(provenance.algorithm.starts_with("mash-rust-semantic-v1;"));
        assert_eq!(
            provenance.embedding_recipe.as_deref(),
            Some("synthetic-category-recipe")
        );
        assert_eq!(
            provenance.embedding_model.as_deref(),
            Some("synthetic-category-model")
        );
        assert_eq!(provenance.device, "cpu");
        assert!(!provenance.software.contains_key("nalgebra"));
        assert!(!provenance.software.contains_key("scikit-learn"));
        assert!(charts.contains_key("summary"));
        assert!(charts.contains_key("timeline"));
        assert_eq!(topic_weights.len(), 3);
        assert!(
            topic_weights
                .values()
                .all(|values| values.len() == units.len())
        );
    }
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_categories_current_client_fits_with_focus_and_presentation() {
    journey(mash_model::service_protocol::PROTOCOL).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_categories_previous_dataset_client_fits_with_focus_and_presentation() {
    journey(mash_model::service_protocol::OLDEST_CLIENT).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_categories_refuse_invalid_embedding_inputs_and_small_response() {
    let (_directory, fixture) = seeded().await;
    let server = serve(application(&fixture), Probe::default()).await;
    let protocol = mash_model::service_protocol::PROTOCOL;
    let body = request(&server, protocol, false).await;
    for (kind, expected) in [
        ("missing", "embeddings_required"),
        ("fingerprint", "invalid_embeddings"),
        ("zero", "invalid_embeddings"),
        ("dimensions", "invalid_embeddings"),
        ("empty", "empty_analysis"),
        ("response", "result_too_large"),
    ] {
        let mut invalid = body.clone();
        match kind {
            "missing" => {
                invalid.as_object_mut().unwrap().remove("embedding_batch");
            }
            "fingerprint" => {
                invalid["embedding_batch"]["vectors"][0]["fingerprint"] =
                    serde_json::json!("forged");
            }
            "zero" => {
                invalid["embedding_batch"]["vectors"][0]["values"] = serde_json::json!([0.0, 0.0]);
            }
            "dimensions" => invalid["embedding_batch"]["dimensions"] = serde_json::json!(3),
            "empty" => {
                invalid.as_object_mut().unwrap().remove("embedding_batch");
                invalid["request"]["selection"] = serde_json::json!({"agents":[]});
            }
            "response" => {
                invalid["request"]["limits"] = serde_json::json!({"max_response_bytes":1024});
            }
            _ => unreachable!(),
        }
        let answer: serde_json::Value =
            serde_json::from_slice(&bytes(&server, protocol, &invalid).await).unwrap();
        assert_eq!(answer["ok"], false, "{kind}: {answer}");
        assert_eq!(answer["error"]["code"], expected, "{kind}: {answer}");
    }
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_categories_final_read_refuses_canonical_forget() {
    let (_directory, fixture) = seeded().await;
    let initial = serve(application(&fixture), Probe::default()).await;
    let protocol = mash_model::service_protocol::PROTOCOL;
    let body = request(&initial, protocol, false).await;
    let pause = Arc::new(PreparePause::default());
    let mut application = application(&fixture);
    application.prepare_pause = Some(pause.clone());
    let server = serve(application, Probe::default()).await;
    let response = tokio::spawn(async move { bytes(&server, protocol, &body).await });
    tokio::time::timeout(Duration::from_secs(10), pause.arrived.notified())
        .await
        .unwrap();
    let forgotten = fixture
        .store
        .forget(
            &fixture.identity,
            mash_protocol::shared::protocol::Forget {
                id: "native-topic-0".into(),
                node_id: None,
            },
        )
        .await
        .unwrap();
    assert!(forgotten.forgotten);
    pause.resume.notify_one();
    let answer: serde_json::Value = serde_json::from_slice(&response.await.unwrap()).unwrap();
    assert_eq!(answer["ok"], false);
    assert_eq!(answer["error"]["code"], "source_changed");
    fixture.cleanup().await;
}

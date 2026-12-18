//! Canonical focused NMF/LDA journeys with no Python runtime configured.
use super::{
    categories::{application, bytes, seeded},
    *,
};
use mash_protocol::insights::{
    analysis::{EmbeddingBatch, EmbeddingVector},
    analysis_result::Result as AnalysisResult,
};

async fn request(
    server: &Served,
    protocol: u32,
    algorithm: &str,
    exclude_all: bool,
) -> serde_json::Value {
    let mut body = serde_json::json!({"operation":"analysis","request":{
        "action":"prepare","topic_count":1,"controls":{
            "topic_algorithm":algorithm,
            "focus":{"description":"orchard","min_similarity":0.9}
        }
    }});
    if let Some(dataset) = topics::legacy_dataset(server, protocol).await {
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
    vectors.extend(guidance.into_iter().map(|item| {
        assert_eq!(item.key, "focus");
        EmbeddingVector {
            fingerprint: item.fingerprint,
            values: if exclude_all {
                vec![-1.0, 0.0]
            } else {
                vec![1.0, 0.0]
            },
        }
    }));
    body["embedding_batch"] = serde_json::to_value(EmbeddingBatch {
        vectors,
        recipe: "synthetic-focus-recipe".into(),
        model: "synthetic-focus-model".into(),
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
    let mut fingerprint = None;
    for algorithm in ["nmf", "lda"] {
        for exclude_all in [false, true] {
            let body = request(&server, protocol, algorithm, exclude_all).await;
            let result: AnalysisResult =
                mash_protocol::insights::answer(&bytes(&server, protocol, &body).await, None)
                    .unwrap();
            let AnalysisResult::Topics {
                topics,
                units,
                topic_weights,
                provenance,
                coverage,
                focus_excluded,
                charts,
                warnings,
                ..
            } = result
            else {
                panic!("focused result")
            };
            assert_eq!(units.len(), if exclude_all { 0 } else { 2 });
            assert_eq!(topics.len(), usize::from(!exclude_all));
            assert_eq!(coverage.selected_units, 4);
            assert_eq!(coverage.analysed_units, if exclude_all { 0 } else { 2 });
            assert_eq!(
                coverage.focus_excluded_units,
                if exclude_all { 4 } else { 2 }
            );
            assert_eq!(focus_excluded.len(), if exclude_all { 4 } else { 2 });
            assert!(provenance.algorithm.starts_with("mash-rust-topic-v1;"));
            assert_eq!(
                provenance.request.controls.focus.unwrap().description,
                "orchard"
            );
            assert_eq!(
                provenance.embedding_recipe.as_deref(),
                Some("synthetic-focus-recipe")
            );
            assert_eq!(
                provenance.embedding_model.as_deref(),
                Some("synthetic-focus-model")
            );
            assert_eq!(provenance.device, "cpu");
            assert!(!provenance.software.contains_key("scikit-learn"));
            if let Some(fingerprint) = &fingerprint {
                assert_eq!(&provenance.input_fingerprint, fingerprint);
            } else {
                fingerprint = Some(provenance.input_fingerprint);
            }
            assert!(charts.contains_key("summary"));
            assert!(charts.contains_key("timeline"));
            assert!(
                topic_weights
                    .values()
                    .all(|values| values.len() == units.len())
            );
            if exclude_all {
                assert!(provenance.algorithm.contains("no-fit"));
                assert!(!provenance.software.contains_key("nalgebra"));
                assert!(warnings.iter().any(
                    |warning| warning == "No selected chats meet the semantic focus threshold."
                ));
            }
        }
    }
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_focused_current_client_fits_and_excludes_all_with_presentation() {
    journey(mash_model::service_protocol::PROTOCOL).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_focused_previous_dataset_client_fits_and_excludes_all_with_presentation() {
    journey(mash_model::service_protocol::OLDEST_CLIENT).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL/Qdrant"]
async fn insights_native_focused_refuses_bad_batch_preserves_empty_priority_and_bounds() {
    let (_directory, fixture) = seeded().await;
    let server = serve(application(&fixture), Probe::default()).await;
    let protocol = mash_model::service_protocol::PROTOCOL;
    let body = request(&server, protocol, "nmf", false).await;
    for (kind, expected) in [
        ("missing", "embeddings_required"),
        ("fingerprint", "invalid_embeddings"),
        ("zero", "invalid_embeddings"),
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
async fn insights_native_focused_final_read_refuses_canonical_forget() {
    let (_directory, fixture) = seeded().await;
    let initial = serve(application(&fixture), Probe::default()).await;
    let protocol = mash_model::service_protocol::PROTOCOL;
    let body = request(&initial, protocol, "nmf", false).await;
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

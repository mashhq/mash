//! Explicit installed-model calibration; never part of a production build.
#[cfg(feature = "test-support")]
use crate::test_support::{Service, client};
#[cfg(feature = "test-support")]
use mash_protocol::insights::stored_topics::{self, Embeddings, Freshness};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "test-support")]
use std::time::{Duration, Instant};

#[cfg(feature = "test-support")]
mod corpus;
mod memory;

static ACTIVE: AtomicBool = AtomicBool::new(false);
static FAILED: AtomicBool = AtomicBool::new(false);

pub(crate) fn stage(name: &str) {
    if ACTIVE.load(Ordering::Relaxed) {
        memory::sample(name);
    }
}

pub(crate) fn embedding(inputs: usize, load_ms: u64, inference_ms: u64) {
    if ACTIVE.load(Ordering::Relaxed) {
        println!("embedding inputs={inputs} model_load_ms={load_ms} inference_ms={inference_ms}");
    }
}

pub(crate) fn failure(message: &str) {
    if ACTIVE.load(Ordering::Relaxed) {
        eprintln!("calibration maintenance failed: {message}");
        FAILED.store(true, Ordering::Relaxed);
    }
}

#[cfg(feature = "test-support")]
async fn read(service: &Service, query: &stored_topics::Query) -> stored_topics::Result {
    let start = Instant::now();
    let response = client()
        .post(format!("{}/v1/analytics/topics", service.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .json(query)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.bytes().await.unwrap();
    println!(
        "http status={} elapsed_ms={} bytes={}",
        status.as_u16(),
        start.elapsed().as_millis(),
        bytes.len()
    );
    assert!(status.is_success(), "{}", String::from_utf8_lossy(&bytes));
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg(feature = "test-support")]
#[ignore = "explicit 1000-turn installed-model calibration with owned disposable backends"]
#[expect(
    clippy::too_many_lines,
    reason = "one measured cold build and its HTTP assertions"
)]
async fn installed_model_full_pipeline_1000() {
    assert_eq!(std::env::var("MASH_TOPIC_CALIBRATION").unwrap(), "1000");
    assert_eq!(std::env::var("HF_HUB_OFFLINE").unwrap(), "1");
    assert_eq!(std::env::var("TRANSFORMERS_OFFLINE").unwrap(), "1");
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    assert_eq!(models, std::path::Path::new("/home/james/.mash/models"));
    assert!(mash_search::semantic::Models::new(models.clone()).is_installed());
    ACTIVE.store(true, Ordering::Relaxed);
    let monitoring = memory::Monitor::start();
    stage("trial_begin");
    let directory = tempfile::tempdir().unwrap();
    // Canonical HTTP ingestion/turn derivation, with lexical publication only:
    // there is no model pool or topic owner during fixture construction.
    let seed = Service::start(directory.path()).await;
    stage("fixture_ready_seed_begin");
    for index in 0..40 {
        seed.seed(&corpus::chat(index)).await;
    }
    stage("seed_end");
    let recipe = super::recipe();
    let allowed = [seed.identity.node_id.clone()];
    let snapshot = seed
        .store
        .history()
        .dialogue_topics_snapshot(&seed.identity.group_id, &allowed, &recipe)
        .await
        .unwrap();
    assert_eq!(snapshot.inputs.len(), 1000);
    assert!(
        snapshot
            .inputs
            .iter()
            .all(|input| input.text.chars().count() == 2048)
    );
    assert!(snapshot.inputs.iter().all(|input| input.vector.is_empty()));
    let input_bytes: usize = snapshot
        .inputs
        .iter()
        .map(|input| input.text.len() + input.message_ids.iter().map(String::len).sum::<usize>())
        .sum();
    println!(
        "corpus turns=1000 chats=40 messages=2000 prepared_and_id_bytes={input_bytes} recipe={recipe}"
    );
    assert_eq!(snapshot.certificate.generation, 0);
    let source = snapshot.certificate.sources[0].source_id.clone().unwrap();
    drop(snapshot);
    let identities = std::collections::HashMap::from([(
        blake3::hash(std::env::var("MASH_TEST_API_TOKEN").unwrap().as_bytes()),
        seed.identity.clone(),
    )]);
    let measured = Service::with_store(
        seed.store.clone().with_models(models),
        identities,
        seed.identity.clone(),
    )
    .await;
    assert!(matches!(
        measured.app.store.embedding().1,
        mash_search::config::Embeddings::Local { .. }
    ));
    // This is the real Axum router plus the same maintenance::spawn owner used
    // by serve.rs. The test router fixture alone does not start maintenance.
    stage("owner_start");
    let owner = super::spawn(measured.app.clone());
    let waiting = Instant::now();
    loop {
        assert!(
            !FAILED.load(Ordering::Relaxed),
            "maintenance failed; never retry model work automatically"
        );
        let certificate = measured
            .store
            .history()
            .stored_dialogue_certificate(&measured.identity.group_id)
            .await
            .unwrap();
        if certificate.is_some() {
            break;
        }
        assert!(
            waiting.elapsed() < Duration::from_secs(480),
            "cold publication not completed"
        );
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    stage("published_observed");
    // Stop the owner before forget so this calibration performs one cold
    // model pass only, without an overlapping automatic second build.
    owner.abort();
    assert!(owner.await.unwrap_err().is_cancelled());
    let result = read(&measured, &stored_topics::Query::default()).await;
    assert_eq!(result.freshness, Freshness::Current);
    assert_eq!(result.embeddings, Embeddings::Installed);
    assert_eq!(result.recipe.as_deref(), Some(recipe.as_str()));
    assert_eq!(result.generation, 1);
    assert_eq!(result.coverage.selected_turns, 1000);
    assert_eq!(result.coverage.processed_turns, 1000);
    assert_eq!(result.members.len(), 1000);
    assert!(
        result
            .members
            .iter()
            .all(|member| !member.title.contains("ghp_"))
    );
    assert!(!result.topics.is_empty());
    assert!(
        result.topics.iter().all(|topic| topic.centroid.len() == 384
            && topic.centroid.iter().all(|value| value.is_finite()))
    );
    assert_eq!(measured.mutations.available_permits(), 4);
    let vectors = measured
        .store
        .history()
        .dialogue_topics_snapshot(&measured.identity.group_id, &allowed, &recipe)
        .await
        .unwrap();
    assert!(vectors.inputs.iter().all(|input| input.vector.len() == 384
        && input.vector.iter().all(|value| value.is_finite())
        && (input.vector.iter().map(|value| value * value).sum::<f32>() - 1.0).abs() < 0.001));
    drop(vectors);
    println!(
        "result generation={} topics={} classified={} outliers={} sources={} warnings={:?}",
        result.generation,
        result.topics.len(),
        result.coverage.classified_turns,
        result.coverage.outlier_turns,
        result.sources.len(),
        result.warnings
    );
    let query = stored_topics::Query {
        selection: mash_protocol::analytics::QueryScope {
            chats: Some(vec![mash_protocol::analytics::ChatRef {
                source_id: source,
                chat_id: "calibration-00".into(),
            }]),
            ..Default::default()
        },
        ..Default::default()
    };
    let scoped = read(&measured, &query).await;
    assert_eq!(scoped.members.len(), 25);
    assert!(
        scoped
            .members
            .iter()
            .all(|member| member.chat_id == "calibration-00")
    );
    assert!(
        scoped
            .members
            .iter()
            .all(|member| !member.message_ids.is_empty())
    );
    stage("http_reads_end_forget_begin");
    let forgotten = client()
        .post(format!("{}/v1/forget", measured.url))
        .bearer_auth(std::env::var("MASH_TEST_API_TOKEN").unwrap())
        .json(&mash_protocol::shared::protocol::Forget {
            id: "calibration-00".into(),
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
    let after = read(&measured, &query).await;
    assert!(after.members.is_empty());
    assert!(after.topics.is_empty());
    assert_eq!(after.coverage.selected_turns, 0);
    stage("forget_verified_cleanup_begin");
    measured.cleanup().await;
    stage("trial_end");
    monitoring.finish();
    ACTIVE.store(false, Ordering::Relaxed);
}

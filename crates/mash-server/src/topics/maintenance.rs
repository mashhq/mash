//! Service-owned deterministic maintenance, outside every read path.
use super::{dialogue_build, embed::Embedder};
use crate::{App, AppError};
use mash_history::history::{
    DIALOGUE_GROUPING, DIALOGUE_KEYWORDS, DIALOGUE_PREPARATION, DialogueCertificate, TopicKind,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, atomic::AtomicBool};

#[cfg(all(test, feature = "test-support"))]
pub(super) mod calibration;

static GROUPING: std::sync::LazyLock<Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(2)));

pub(crate) fn recipe() -> String {
    format!(
        "{}:dialogue:{}",
        mash_search::semantic::SHARED_EMBEDDING_GENERATION,
        blake3::hash(
            format!(
                "{DIALOGUE_GROUPING}\n{DIALOGUE_PREPARATION}\n{DIALOGUE_KEYWORDS}\n{}",
                mash_model::redaction::rules()
            )
            .as_bytes()
        )
        .to_hex()
    )
}

pub(crate) fn same_inputs(a: &DialogueCertificate, b: &DialogueCertificate) -> bool {
    a.sources == b.sources && a.canonical == b.canonical && a.recipe == b.recipe
}

/// Background grouping never initiates potentially billable remote work.
/// Remote embeddings remain supported by the explicit existing operations.
pub(crate) fn embedder(app: &App) -> Result<Embedder, String> {
    let (models, execution) = app.store.embedding();
    let local = mash_search::config::Embeddings::Local {
        accelerated: execution.accelerated(),
    };
    Embedder::of(models, &local)
}

fn nodes(app: &App, group: &str) -> Vec<String> {
    app.nodes
        .current()
        .tokens
        .values()
        .filter(|identity| identity.group_id == group)
        .map(|identity| identity.node_id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// A single owner coalesces notifications with a periodic catch-up for import,
/// forget and source roster changes. Two groups may build at once; each group
/// has only one worker. A failed immutable input is not automatically retried.
pub(crate) fn spawn(app: App) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        use futures_util::StreamExt as _;
        app.deployment.wait().await;
        let mut attempted = HashMap::<String, DialogueCertificate>::new();
        loop {
            let groups: Vec<String> = app
                .nodes
                .current()
                .tokens
                .values()
                .map(|identity| identity.group_id.clone())
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            let mut work = futures_util::stream::iter(groups)
                .map(|group| {
                    let app = app.clone();
                    let before = attempted.get(&group).cloned();
                    async move {
                        let result = maintain(&app, &group, before.as_ref()).await;
                        (group, result)
                    }
                })
                .buffer_unordered(2);
            let mut completed = Vec::new();
            while let Some((group, result)) = work.next().await {
                match result {
                    Ok(Some(certificate)) => completed.push((group, certificate)),
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(%group,message=%error.error.message,"dialogue topics remain stale");
                    }
                }
            }
            drop(work);
            attempted.extend(completed);
            tokio::select! {
                ()=app.topic_changes.notified()=>{},
                ()=tokio::time::sleep(std::time::Duration::from_secs(30))=>{},
            }
            // Debounce bursts of canonical commands without holding database
            // or model capacity. A certificate always checks the latest state.
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    })
}

async fn maintain(
    app: &App,
    group: &str,
    attempted: Option<&DialogueCertificate>,
) -> Result<Option<DialogueCertificate>, AppError> {
    let allowed = nodes(app, group);
    let recipe = recipe();
    let history = app.store.history();
    let expected = history
        .dialogue_topics_certificate(group, &allowed, &recipe)
        .await?;
    if attempted.is_some_and(|before| same_inputs(before, &expected)) {
        return Ok(None);
    }
    if history
        .stored_dialogue_certificate(group)
        .await?
        .as_ref()
        .is_some_and(|before| same_inputs(before, &expected))
    {
        return Ok(Some(expected));
    }
    // The next maintenance pass can observe an explicit model install.
    let Ok(embedder) = embedder(app) else {
        return Ok(None);
    };
    let outcome = refresh(app, group, &allowed, &recipe, &embedder).await;
    if let Err(error) = outcome {
        #[cfg(all(test, feature = "test-support"))]
        calibration::failure(&error.error.message);
        tracing::warn!(%group,message=%error.error.message,"dialogue topics were not published");
    }
    Ok(Some(expected))
}

async fn refresh(
    app: &App,
    group: &str,
    allowed: &[String],
    recipe: &str,
    embedder: &Embedder,
) -> Result<(), AppError> {
    let history = app.store.history();
    #[cfg(all(test, feature = "test-support"))]
    calibration::stage("snapshot_begin");
    let mut snapshot = history
        .dialogue_topics_snapshot(group, allowed, recipe)
        .await?;
    #[cfg(all(test, feature = "test-support"))]
    calibration::stage("snapshot_end");
    let needed: Vec<usize> = snapshot
        .inputs
        .iter()
        .enumerate()
        .filter_map(|(index, input)| input.vector.is_empty().then_some(index))
        .collect();
    let texts = needed
        .iter()
        .map(|index| snapshot.inputs[*index].text.clone())
        .collect();
    let vectors = embedder
        .embed(texts)
        .await
        .map_err(|halt| AppError::model(halt.0))?;
    #[cfg(all(test, feature = "test-support"))]
    calibration::stage("embedding_end");
    for (index, vector) in needed.into_iter().zip(vectors) {
        snapshot.inputs[index].vector = vector;
    }
    let expected = snapshot.certificate.clone();
    let group_owned = group.to_owned();
    let now = jiff::Timestamp::now().as_millisecond();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let permit = GROUPING
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| AppError::internal("topic grouping is closed"))?;
    #[cfg(all(test, feature = "test-support"))]
    calibration::stage("grouping_begin");
    let work = mash_search::blocking(move || {
        // Timeout drops the waiting future, but the actual numerical worker
        // retains admission until it observes cancellation and exits.
        let _permit = permit;
        dialogue_build::build(&group_owned, snapshot, now, &worker_cancel)
            .map_err(|halt| AppError::model(halt.0))
    });
    let built = tokio::time::timeout(std::time::Duration::from_mins(5), work)
        .await
        .map_err(|_| {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            AppError::model("dialogue topic grouping exceeded its five minute work limit")
        })??;
    #[cfg(all(test, feature = "test-support"))]
    calibration::stage("grouping_end_publication_begin");
    // Roster reload cannot admit, remove or rename a source between this
    // comparison and the publication commit, including zero-history machines.
    let _roster = app.nodes.publication.read().await;
    if nodes(app, group) != allowed {
        return Ok(());
    }
    let published = history
        .publish_dialogue_topics(
            group,
            &expected,
            &built.topics,
            &built.members,
            &built.mappings,
            now,
        )
        .await?;
    #[cfg(all(test, feature = "test-support"))]
    calibration::stage("publication_end");
    if !published {
        app.topic_changes.notify_one();
    }
    tracing::info!(%group,published,topics=built.topics.len(),turns=built.members.len(),kind=TopicKind::Topic.as_str(),"maintained dialogue topics");
    Ok(())
}

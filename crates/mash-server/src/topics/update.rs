//! Bringing a group's topics up to date at the end of an annotation run.
//!
//! First, without a request: the phrases its chats' latest annotations name
//! are compared with those kept, gone ones are removed, and new ones are
//! embedded and join the nearest base topic when they are close enough to
//! it (`JOIN`). Then the whole hierarchy is built again, with requests, only
//! when it has drifted: there is none yet, what built it changed (version,
//! parameters, embedding recipe, prompts or model), a topic lost its name
//! to a forgotten chat, or the phrases left unplaced reach a tenth of those
//! placed (at least `MIN_UNPLACED`). A rebuild keeps topic ids and base
//! names where membership holds (`build`), and replaces the hierarchy in one
//! transaction; one that stops writes nothing and leaves the phrases waiting
//! for the next run.
use super::build::{self, Halt, Phrase, Steps};
use super::embed::Embedder;
use super::naming::{self, Group, Name, ToGroup, ToName};
use crate::annotations::run::Shared;
use futures_util::StreamExt as _;
use mash_app::model::{Failed, Failure};
use mash_app::topic_history::{HierarchyRow, NewPhrase, PhraseKey, StoredTopics};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

/// Bumped whenever how topics are built changes: every group is rebuilt.
pub(crate) const VERSION: i32 = 1;
/// A new phrase joins the nearest base topic at least this similar to it.
pub(crate) const JOIN: f32 = 0.55;
/// Unplaced phrases that start a rebuild at least.
pub(crate) const MIN_UNPLACED: usize = 12;

/// A digest of the clustering parameters, kept with the hierarchy.
pub(crate) fn parameters() -> String {
    blake3::hash(
        format!(
            "{VERSION}\0{}\0{}\0{}\0{}\0{JOIN}\0{MIN_UNPLACED}\0{}\0{}\0{}",
            build::BASE_SIZE,
            build::TOP,
            build::NEIGHBOURHOOD,
            build::MERGE,
            naming::PER_REQUEST,
            naming::INSIDE,
            naming::NEARBY
        )
        .as_bytes(),
    )
    .to_hex()
    .to_string()
}

/// Whether what built a hierarchy is what would build it now.
pub(crate) fn same_recipe(hierarchy: &HierarchyRow, model: &str) -> bool {
    hierarchy.version == VERSION
        && hierarchy.parameters == parameters()
        && hierarchy.prompt_digest == naming::prompt_digest()
        && hierarchy.model == model
        && hierarchy.recipe == Embedder::recipe()
}

/// Whether the group's topics need building again, and why not otherwise.
pub(crate) fn needs_rebuild(
    stored: &StoredTopics,
    model: &str,
    unplaced: usize,
    placed: usize,
) -> bool {
    match &stored.hierarchy {
        None => unplaced > 0,
        Some(hierarchy) => {
            (unplaced + placed > 0)
                && (!same_recipe(hierarchy, model)
                    || stored.topics.iter().any(|topic| topic.title.is_none())
                    || unplaced >= MIN_UNPLACED.max(placed / 10))
        }
    }
}

/// What bringing the topics up to date came to, for the run's record.
pub(crate) struct Outcome {
    pub(crate) message: Option<String>,
}

/// Bring the group's topics up to date. `rebuild` is false when the run may
/// only place phrases, as Summarize's is.
pub(crate) async fn update(shared: &Shared, rebuild: bool) -> Outcome {
    match refresh(shared, rebuild).await {
        Ok(message) => Outcome { message },
        Err(Halt(reason)) => Outcome {
            message: Some(mash_app::shared::protocol::annotations::clip(
                &format!("Topics were not grouped: {reason}"),
                900,
            )),
        },
    }
}

async fn refresh(shared: &Shared, rebuild: bool) -> Result<Option<String>, Halt> {
    let store = &shared.app.store;
    let (models, execution) = store.embedding();
    let embedder = match Embedder::of(models, execution) {
        Ok(embedder) => embedder,
        Err(reason) => return Ok(Some(reason)),
    };
    let history = store.history();
    let group = &shared.identity.group_id;
    let local = |error: crate::AppError| Halt(error.error.message);
    let wanted = history.wanted_topic_phrases(group).await.map_err(local)?;
    let stored = history.stored_topics(group, true).await.map_err(local)?;
    let recipe = Embedder::recipe();
    let model = shared.service.config.model.clone();
    let usable = stored
        .hierarchy
        .as_ref()
        .is_some_and(|hierarchy| same_recipe(hierarchy, &model));
    let kept: HashSet<PhraseKey> = stored
        .phrases
        .iter()
        .filter(|phrase| phrase.recipe == recipe)
        .map(mash_app::topic_history::StoredPhrase::key)
        .collect();
    let wanted_set: HashSet<&PhraseKey> = wanted.iter().collect();
    let remove: Vec<PhraseKey> = stored
        .phrases
        .iter()
        .map(mash_app::topic_history::StoredPhrase::key)
        .filter(|key| !wanted_set.contains(key))
        .collect();
    let add: Vec<&PhraseKey> = wanted.iter().filter(|key| !kept.contains(*key)).collect();
    let vectors = embedder
        .embed(add.iter().map(|key| key.phrase.clone()).collect())
        .await?;
    let bases: Vec<(&str, &[f32])> = stored
        .topics
        .iter()
        .filter(|topic| usable && topic.level == 0)
        .map(|topic| (topic.id.as_str(), topic.centroid.as_slice()))
        .collect();
    let new: Vec<NewPhrase> = add
        .into_iter()
        .zip(vectors)
        .map(|(key, vector)| {
            let placed = bases
                .iter()
                .map(|(id, centre)| (*id, super::cluster::dot(&vector, centre)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(_, similarity)| *similarity >= JOIN)
                .map(|(id, similarity)| ((*id).to_owned(), similarity));
            NewPhrase {
                key: key.clone(),
                vector,
                placed,
            }
        })
        .collect();
    let joined = new.iter().filter(|phrase| phrase.placed.is_some()).count();
    history
        .sync_topic_phrases(group, &recipe, &remove, &new)
        .await
        .map_err(local)?;
    let stored = history.stored_topics(group, true).await.map_err(local)?;
    let unplaced = stored
        .phrases
        .iter()
        .filter(|p| p.topic_id.is_none())
        .count();
    let placed = stored.phrases.len() - unplaced;
    if !rebuild || !needs_rebuild(&stored, &model, unplaced, placed) {
        return Ok(None);
    }
    if !shared.sending() {
        return Ok(Some(
            "Topics were not grouped again: the run stopped before it got to them.".to_owned(),
        ));
    }
    tracing::info!(
        phrases = stored.phrases.len(),
        joined,
        unplaced,
        "rebuilding topics"
    );
    rebuild_all(shared, &embedder, stored).await.map(|()| None)
}

/// Build the hierarchy again and replace the stored one.
async fn rebuild_all(
    shared: &Shared,
    embedder: &Embedder,
    stored: StoredTopics,
) -> Result<(), Halt> {
    let phrases: Vec<Phrase> = stored
        .phrases
        .iter()
        .map(|phrase| Phrase {
            key: phrase.key(),
            vector: phrase.vector.clone(),
            previous: phrase.topic_id.clone(),
        })
        .collect();
    let before = spent(shared);
    let now = jiff::Timestamp::now().as_millisecond();
    let steps = Steps {
        embed: |texts: Vec<String>| embedder.embed(texts),
        name: |tasks: Vec<ToName>| name_all(shared, tasks),
        group: |topics: Vec<ToGroup>, want: usize| group_one(shared, topics, want),
    };
    let group = &shared.identity.group_id;
    let built = build::build(group, &phrases, &stored.topics, now, &steps).await?;
    let after = spent(shared);
    let hierarchy = HierarchyRow {
        version: VERSION,
        recipe: Embedder::recipe(),
        parameters: parameters(),
        prompt_digest: naming::prompt_digest(),
        model: shared.service.config.model.clone(),
        run_id: Some(shared.active.id.clone()),
        built_at: now,
        built_phrases: i64::try_from(phrases.len()).unwrap_or(i64::MAX),
        input_tokens: i64::try_from(after.0 - before.0).unwrap_or(0),
        output_tokens: i64::try_from(after.1 - before.1).unwrap_or(0),
    };
    shared
        .app
        .store
        .history()
        .replace_topics(group, &hierarchy, &built.topics, &built.placements)
        .await
        .map_err(|error| Halt(error.error.message))
}

fn spent(shared: &Shared) -> (u64, u64) {
    shared
        .active
        .run
        .lock()
        .map(|run| (run.input_tokens, run.output_tokens))
        .unwrap_or_default()
}

fn tokens(shared: &Shared, input: Option<u64>, output: Option<u64>) {
    shared.record(|run| {
        run.input_tokens += input.unwrap_or(0);
        run.output_tokens += output.unwrap_or(0);
    });
}

/// What a failed request means for the build: it stops, and for a refusal
/// every request would meet, so does the run.
fn halted(shared: &Shared, failed: &Failed) -> Halt {
    let said = failed.error.error.message.clone();
    if matches!(
        failed.failure,
        Failure::Refused | Failure::Credit | Failure::Unsupported | Failure::Limited
    ) {
        shared.stop(said.clone());
    }
    Halt(said)
}

/// Whether another request may go: the run is not cancelled or stopped and
/// the month's limit is not reached.
fn may_send(shared: &Shared) -> Result<(), Halt> {
    if shared.active.cancel.load(Ordering::SeqCst) {
        return Err(Halt("the run was cancelled".into()));
    }
    if !shared.sending() {
        return Err(Halt("the run stopped".into()));
    }
    Ok(())
}

/// Name base topics a few requests at a time. A request whose reply failed
/// Mash's checks after its correction leaves its topics unnamed; a request
/// that failed stops the build.
async fn name_all(shared: &Shared, tasks: Vec<ToName>) -> Result<HashMap<String, Name>, Halt> {
    let concurrency = shared
        .service
        .config
        .group(&shared.identity.group_id)
        .map_or(1, |group| group.concurrency.max(1));
    let batches: Vec<Vec<ToName>> = tasks
        .chunks(naming::PER_REQUEST)
        .map(<[ToName]>::to_vec)
        .collect();
    let mut answers = futures_util::stream::iter(batches)
        .map(|batch| async move {
            may_send(shared)?;
            let endpoint = shared.endpoint();
            let written = naming::name(&endpoint, shared.service.config.max_reply_tokens, &batch)
                .await
                .map_err(|failed| halted(shared, &failed))?;
            tokens(shared, written.input_tokens, written.output_tokens);
            Ok::<_, Halt>(written.outcome)
        })
        .buffer_unordered(usize::try_from(concurrency).unwrap_or(1));
    let mut names = HashMap::new();
    while let Some(answer) = answers.next().await {
        match answer? {
            Ok(named) => names.extend(named),
            Err(reason) => tracing::warn!(%reason, "some topics were left unnamed"),
        }
    }
    Ok(names)
}

/// Group one neighbourhood; a reply that still fails Mash's checks stops
/// the build, as no level can be built without it.
async fn group_one(shared: &Shared, topics: Vec<ToGroup>, want: usize) -> Result<Vec<Group>, Halt> {
    may_send(shared)?;
    let endpoint = shared.endpoint();
    let written = naming::group(
        &endpoint,
        shared.service.config.max_reply_tokens,
        &topics,
        want,
    )
    .await
    .map_err(|failed| halted(shared, &failed))?;
    tokens(shared, written.input_tokens, written.output_tokens);
    written.outcome.map_err(Halt)
}

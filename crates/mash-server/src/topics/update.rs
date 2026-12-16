//! Bringing a group's topics and subjects up to date at the end of an
//! annotation run.
//!
//! First, without a request: the phrases (or choice subjects) its chats'
//! latest annotations name are compared with those kept, gone ones are
//! removed, and new ones are embedded and placed when close enough: a topic
//! phrase in the nearest base topic (`recipe::JOIN`), a subject in the
//! subject of the same spelling or of the nearest spelling
//! (`subjects::JOIN`). Then they are built again, with requests, only when
//! they drifted (`recipe::needs_rebuild`). A rebuild keeps ids and names
//! where membership holds, and replaces what was kept in one transaction;
//! one that stops writes nothing and leaves the phrases waiting for the next
//! run.
use super::build::{self, Halt, Phrase, Steps};
use super::embed::Embedder;
use super::merging::{self, Merged, ToMerge};
use super::naming::{self, Group, Name, ToGroup, ToName};
use super::recipe::{self, needs_rebuild, same_recipe};
use super::subjects::{self, spelling};
use crate::annotations::run::Shared;
use futures_util::StreamExt as _;
use mash_app::model::{Failed, Failure};
use mash_app::topic_history::{HierarchyRow, NewPhrase, PhraseKey, StoredTopics, TopicKind};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

/// What bringing the topics up to date came to, for the run's record.
pub(crate) struct Outcome {
    pub(crate) message: Option<String>,
}

/// Bring the group's topics, then its subjects, up to date. `rebuild` is
/// false when the run may only place phrases, as Summarize's is.
pub(crate) async fn update(shared: &Shared, rebuild: bool) -> Outcome {
    let mut said = Vec::new();
    for (kind, what) in [
        (TopicKind::Topic, "Topics were not grouped"),
        (TopicKind::Subject, "Subjects were not merged"),
    ] {
        match refresh(shared, rebuild, kind).await {
            Ok(Some(message)) if !said.contains(&message) => said.push(message),
            Ok(_) => {}
            Err(Halt(reason)) => said.push(format!("{what}: {reason}")),
        }
    }
    Outcome {
        message: (!said.is_empty())
            .then(|| mash_app::shared::protocol::annotations::clip(&said.join(" "), 900)),
    }
}

async fn refresh(shared: &Shared, rebuild: bool, kind: TopicKind) -> Result<Option<String>, Halt> {
    let store = &shared.app.store;
    let (models, execution) = store.embedding();
    let embedder = match Embedder::of(models, execution) {
        Ok(embedder) => embedder,
        Err(reason) => return Ok(Some(reason)),
    };
    let history = store.history();
    let group = &shared.identity.group_id;
    let local = |error: crate::AppError| Halt(error.error.message);
    let wanted = history
        .wanted_topic_phrases(group, kind)
        .await
        .map_err(local)?;
    let stored = history
        .stored_topics(group, kind, true)
        .await
        .map_err(local)?;
    let recipe = Embedder::recipe();
    let model = shared.service.config.model.clone();
    let usable = stored
        .hierarchy
        .as_ref()
        .is_some_and(|hierarchy| same_recipe(hierarchy, &model, kind));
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
    let where_to = Places::new(&stored, usable, kind);
    let new: Vec<NewPhrase> = add
        .into_iter()
        .zip(vectors)
        .map(|(key, vector)| NewPhrase {
            placed: where_to.place(&key.phrase, &vector),
            key: key.clone(),
            vector,
        })
        .collect();
    let joined = new.iter().filter(|phrase| phrase.placed.is_some()).count();
    history
        .sync_topic_phrases(group, kind, &recipe, &remove, &new)
        .await
        .map_err(local)?;
    let stored = history
        .stored_topics(group, kind, true)
        .await
        .map_err(local)?;
    let unplaced = stored
        .phrases
        .iter()
        .filter(|p| p.topic_id.is_none())
        .count();
    let placed = stored.phrases.len() - unplaced;
    if !rebuild || !needs_rebuild(&stored, &model, kind, unplaced, placed) {
        return Ok(None);
    }
    if !shared.sending() {
        return Ok(Some(format!(
            "{} were not built again: the run stopped before it got to them.",
            if kind == TopicKind::Topic {
                "Topics"
            } else {
                "Subjects"
            }
        )));
    }
    tracing::info!(
        phrases = stored.phrases.len(),
        joined,
        unplaced,
        kind = kind.as_str(),
        "rebuilding topics"
    );
    rebuild_all(shared, &embedder, stored, kind)
        .await
        .map(|()| None)
}

/// Where a new phrase is placed without a request.
enum Places<'a> {
    /// Topics: the nearest base topic, when close enough.
    Topics(Vec<(&'a str, &'a [f32])>),
    /// Subjects: the subject of the same spelling, else of the nearest
    /// placed spelling, when close enough.
    Subjects {
        spelled: HashMap<String, &'a str>,
        placed: Vec<(&'a str, &'a [f32])>,
    },
}

impl<'a> Places<'a> {
    fn new(stored: &'a StoredTopics, usable: bool, kind: TopicKind) -> Self {
        if !usable {
            return Self::Topics(Vec::new());
        }
        match kind {
            TopicKind::Topic => Self::Topics(
                stored
                    .topics
                    .iter()
                    .filter(|topic| topic.level == 0)
                    .map(|topic| (topic.id.as_str(), topic.centroid.as_slice()))
                    .collect(),
            ),
            TopicKind::Subject => {
                let placed: Vec<(&str, &[f32], &str)> = stored
                    .phrases
                    .iter()
                    .filter_map(|p| {
                        Some((
                            p.topic_id.as_deref()?,
                            p.vector.as_slice(),
                            p.phrase.as_str(),
                        ))
                    })
                    .collect();
                Self::Subjects {
                    spelled: placed
                        .iter()
                        .map(|(id, _, text)| (spelling(text), *id))
                        .collect(),
                    placed: placed
                        .into_iter()
                        .map(|(id, vector, _)| (id, vector))
                        .collect(),
                }
            }
        }
    }

    fn nearest(candidates: &[(&str, &[f32])], vector: &[f32], join: f32) -> Option<(String, f32)> {
        candidates
            .iter()
            .map(|(id, centre)| (*id, super::cluster::dot(vector, centre)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .filter(|(_, similarity)| *similarity >= join)
            .map(|(id, similarity)| (id.to_owned(), similarity))
    }

    fn place(&self, phrase: &str, vector: &[f32]) -> Option<(String, f32)> {
        match self {
            Self::Topics(bases) => Self::nearest(bases, vector, recipe::JOIN),
            Self::Subjects { spelled, placed } => spelled
                .get(&spelling(phrase))
                .map(|id| ((*id).to_owned(), 1.0))
                .or_else(|| Self::nearest(placed, vector, subjects::JOIN)),
        }
    }
}

/// Build the hierarchy again and replace the stored one.
async fn rebuild_all(
    shared: &Shared,
    embedder: &Embedder,
    stored: StoredTopics,
    kind: TopicKind,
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
    let built = match kind {
        TopicKind::Topic => build::build(group, &phrases, &stored.topics, now, &steps).await?,
        TopicKind::Subject => {
            subjects::build(
                group,
                &phrases,
                &stored.topics,
                now,
                |spellings: Vec<ToMerge>| merge_one(shared, spellings),
            )
            .await?
        }
    };
    let after = spent(shared);
    let hierarchy = HierarchyRow {
        version: recipe::VERSION,
        recipe: Embedder::recipe(),
        parameters: recipe::parameters(kind),
        prompt_digest: recipe::prompt_digest(kind),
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
        .replace_topics(group, kind, &hierarchy, &built.topics, &built.placements)
        .await
        .map_err(|error| Halt(error.error.message))
}

fn spent(shared: &Shared) -> (u64, u64) {
    shared
        .active
        .run
        .lock()
        .map_or_default(|run| (run.input_tokens, run.output_tokens))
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
            Ok(written) => names.extend(written),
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

/// Merge one neighbourhood of subject spellings; a reply that still fails
/// Mash's checks stops the merge, as subjects cannot be kept without it.
async fn merge_one(shared: &Shared, spellings: Vec<ToMerge>) -> Result<Vec<Merged>, Halt> {
    may_send(shared)?;
    let endpoint = shared.endpoint();
    let written = merging::merge(
        &endpoint,
        shared.service.config.max_reply_tokens,
        &spellings,
    )
    .await
    .map_err(|failed| halted(shared, &failed))?;
    tokens(shared, written.input_tokens, written.output_tokens);
    written.outcome.map_err(Halt)
}

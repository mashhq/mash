//! How a group's topics and subjects stand, and what an annotation run
//! would do of them, before it is started.
use super::embed;
use super::recipe::needs_rebuild;
use super::{build, merging, naming};
use crate::{App, AppError};
use mash_app::shared::protocol::topics::{Estimate, Status};
use mash_app::topic_history::TopicKind;

/// Topic phrases an annotated chat names on average, halved.
const PHRASES_PER_CHAT: u64 = 7;
/// Choice subjects an annotated chat names, at most on average.
const SUBJECTS_PER_CHAT: u64 = 3;
/// Characters a phrase, a spelling or a named topic takes in a request.
const PHRASE_CHARACTERS: u64 = 32;
const SPELLING_CHARACTERS: u64 = 24;
const TOPIC_CHARACTERS: u64 = 140;
/// Characters a token stands for in the estimate.
const CHARACTERS_PER_TOKEN: u64 = 4;

/// How the group's topics stand: counted from what is kept, and whether
/// this service can embed.
pub(crate) async fn status(
    app: &App,
    group: &str,
    model: Option<&str>,
    kind: TopicKind,
) -> Result<Status, AppError> {
    let (models, execution) = app.store.embedding();
    let unavailable = embed::Embedder::of(models, execution).err();
    let history = app.store.history();
    let wanted = history.wanted_topic_phrases(group, kind).await?;
    let stored = history.stored_topics(group, kind, false).await?;
    let recipe = embed::Embedder::recipe();
    let placed: std::collections::HashSet<_> = stored
        .phrases
        .iter()
        .filter(|phrase| phrase.topic_id.is_some() && phrase.recipe == recipe)
        .map(mash_app::topic_history::StoredPhrase::key)
        .collect();
    let phrases = wanted.len();
    let unplaced = wanted.iter().filter(|key| !placed.contains(*key)).count();
    let rebuild = match model {
        Some(model) => needs_rebuild(&stored, model, kind, unplaced, phrases - unplaced),
        None => false,
    };
    Ok(Status {
        built_at: stored
            .hierarchy
            .as_ref()
            .map(|hierarchy| hierarchy.built_at),
        model: stored.hierarchy.map(|hierarchy| hierarchy.model),
        phrases: count(phrases),
        unplaced: count(unplaced),
        rebuild,
        unavailable,
    })
}

/// What a run that sends `chats` would do of topics or subjects: an upper
/// bound, as if none of its new phrases joined and no name were kept.
/// `rebuild` is false for a run that may only place phrases.
pub(crate) async fn estimate(
    app: &App,
    group: &str,
    model: &str,
    chats: u64,
    rebuild: bool,
    kind: TopicKind,
) -> Result<Estimate, AppError> {
    let status = status(app, group, None, kind).await?;
    let mut estimate = Estimate {
        phrases: status.phrases,
        unplaced: status.unplaced,
        expected: match kind {
            TopicKind::Topic => chats * PHRASES_PER_CHAT / 2,
            TopicKind::Subject => chats * SUBJECTS_PER_CHAT,
        },
        unavailable: status.unavailable,
        ..Estimate::default()
    };
    if estimate.unavailable.is_some() || !rebuild {
        return Ok(estimate);
    }
    let stored = app
        .store
        .history()
        .stored_topics(group, kind, false)
        .await?;
    let unplaced = usize::try_from(estimate.unplaced + estimate.expected).unwrap_or(usize::MAX);
    let placed = usize::try_from(estimate.phrases - estimate.unplaced).unwrap_or(0);
    estimate.rebuild = needs_rebuild(&stored, model, kind, unplaced, placed);
    if !estimate.rebuild {
        return Ok(estimate);
    }
    if kind == TopicKind::Subject {
        // Every spelling sent once, in neighbourhoods; none merged before.
        let spellings = estimate.phrases + estimate.expected;
        let requests = spellings.div_ceil(count(build::NEIGHBOURHOOD));
        estimate.requests = requests;
        estimate.topics = spellings;
        estimate.input_tokens = (requests * overhead(merging::MERGING, &merging::schema())
            + spellings * SPELLING_CHARACTERS)
            .div_ceil(CHARACTERS_PER_TOKEN);
        estimate.output_tokens = spellings * merging::OUTPUT_PER_SPELLING;
        return Ok(estimate);
    }
    let phrases = estimate.phrases + estimate.expected;
    let base = phrases.div_ceil(count(build::BASE_SIZE));
    let naming_requests = base.div_ceil(count(naming::PER_REQUEST));
    let shown = count(naming::PER_REQUEST * (naming::INSIDE + naming::NEARBY)) * PHRASE_CHARACTERS;
    estimate.requests = naming_requests;
    estimate.topics = base;
    estimate.input_tokens = naming_requests
        * (overhead(naming::NAMING, &naming::naming_schema()) + shown)
            .div_ceil(CHARACTERS_PER_TOKEN);
    estimate.output_tokens = naming_requests * naming::NAMING_OUTPUT;
    let mut below = base;
    for target in build::targets(usize::try_from(base).unwrap_or(usize::MAX)) {
        let neighbourhoods = below.div_ceil(count(build::NEIGHBOURHOOD));
        let grouped = overhead(naming::GROUPING, &naming::grouping_schema());
        estimate.requests += neighbourhoods;
        estimate.topics += count(target);
        estimate.input_tokens +=
            (neighbourhoods * grouped + below * TOPIC_CHARACTERS).div_ceil(CHARACTERS_PER_TOKEN);
        estimate.output_tokens += below * naming::GROUPING_OUTPUT_PER_TOPIC;
        below = count(target);
    }
    Ok(estimate)
}

fn overhead(instructions: &str, schema: &schemars::Schema) -> u64 {
    count(instructions.len() + serde_json::to_string(schema).map_or(0, |s| s.len()))
}

fn count(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

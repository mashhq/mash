//! How a group's topics and subjects stand, and what an annotation run
//! would do of them, before it is started.
use super::embed;
use super::recipe::needs_rebuild;
use super::{build, merging};
use crate::{App, AppError};
use mash_history::history::TopicKind;
use mash_llm::spend::{count, input_tokens, overhead};
use mash_protocol::shared::protocol::topics::{Estimate, Status};

/// Choice subjects an annotated chat names, at most on average.
const SUBJECTS_PER_CHAT: u64 = 3;
/// Characters a subject spelling takes in a request.
const SPELLING_CHARACTERS: u64 = 24;

/// How the group's topics stand: counted from what is kept, and whether
/// this service can embed.
pub(crate) async fn status(
    app: &App,
    group: &str,
    model: Option<&str>,
    kind: TopicKind,
) -> Result<Status, AppError> {
    if kind == TopicKind::Topic {
        return dialogue_status(app, group).await;
    }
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
        .map(mash_history::history::StoredPhrase::key)
        .collect();
    // Phrases the last build left in no topic wait for nothing.
    let left_out: std::collections::HashSet<_> = stored
        .phrases
        .iter()
        .filter(|phrase| phrase.recipe == recipe && super::recipe::left_out(&stored, phrase))
        .map(mash_history::history::StoredPhrase::key)
        .collect();
    let phrases = wanted.len();
    let unplaced = wanted
        .iter()
        .filter(|key| !placed.contains(*key) && !left_out.contains(*key))
        .count();
    let rebuild = match model {
        Some(model) => needs_rebuild(&stored, model, kind, unplaced, placed.len()),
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

async fn dialogue_status(app: &App, group: &str) -> Result<Status, AppError> {
    let history = app.store.history();
    let mut allowed: Vec<String> = app
        .nodes
        .current()
        .tokens
        .values()
        .filter(|identity| identity.group_id == group)
        .map(|identity| identity.node_id.clone())
        .collect();
    allowed.sort();
    allowed.dedup();
    let current = history
        .dialogue_topics_certificate(group, &allowed, &super::maintenance::recipe())
        .await?;
    let stored = history.stored_dialogue_certificate(group).await?;
    let (wanted, processed) = history.dialogue_topic_counts(group, &allowed).await?;
    let hierarchy = history
        .stored_topics(group, TopicKind::Topic, false)
        .await?
        .hierarchy;
    Ok(Status {
        built_at: hierarchy.as_ref().map(|hierarchy| hierarchy.built_at),
        model: hierarchy
            .filter(|hierarchy| hierarchy.model != "keywords")
            .map(|hierarchy| hierarchy.model),
        phrases: u64::try_from(wanted).unwrap_or(0),
        unplaced: u64::try_from(wanted - processed).unwrap_or(0),
        rebuild: stored
            .as_ref()
            .is_none_or(|stored| !super::maintenance::same_inputs(stored, &current)),
        unavailable: super::maintenance::embedder(app).err(),
    })
}

/// What a run that sends `chats` would do of topics or subjects: an upper
/// bound, as if none of its new phrases joined and no name were kept.
/// `rebuild` is false for a run that may only place phrases. Each request
/// is counted with the `reasoning` tokens it may take.
pub(crate) async fn estimate(
    app: &App,
    group: &str,
    model: &str,
    chats: u64,
    rebuild: bool,
    kind: TopicKind,
    reasoning: u64,
) -> Result<Estimate, AppError> {
    let status = status(app, group, None, kind).await?;
    let mut estimate = Estimate {
        phrases: status.phrases,
        unplaced: status.unplaced,
        expected: match kind {
            TopicKind::Topic => 0,
            TopicKind::Subject => chats * SUBJECTS_PER_CHAT,
        },
        unavailable: status.unavailable,
        ..Estimate::default()
    };
    if kind == TopicKind::Topic {
        // Deterministic maintenance makes no naming/grouping requests. A
        // confirmed annotation run only supplies refinement evidence.
        estimate.expected = 0;
        estimate.rebuild = false;
        return Ok(estimate);
    }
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
    // Every subject spelling sent once, in neighbourhoods; none merged before.
    let spellings = estimate.phrases + estimate.expected;
    let requests = spellings.div_ceil(count(build::NEIGHBOURHOOD));
    estimate.requests = requests;
    estimate.topics = spellings;
    estimate.input_tokens = input_tokens(
        requests * overhead(merging::MERGING, &merging::schema()) + spellings * SPELLING_CHARACTERS,
    );
    estimate.output_tokens = spellings * merging::OUTPUT_PER_SPELLING + requests * reasoning;
    Ok(estimate)
}

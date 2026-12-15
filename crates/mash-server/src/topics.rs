//! Topics: the group's chats grouped by the topic phrases their latest
//! annotations name, built where annotation runs (this service) at the end
//! of each run, with the same model service, opt-in and limits; see
//! `update` for when and how, and `build` for what Mash took from Clio.
//! The route lists them for the dashboard and agents; SQL reads them
//! through the `topics`, `chat_topics` and `topic_phrases` views.
use crate::{ApiError, App, AppError, Identity, json};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_app::analytics::{self, Scalar};
use mash_app::shared::protocol::topics::{Estimate, Request, Status, Topic, Topics};
use std::collections::BTreeMap;

pub(crate) mod build;
pub(crate) mod cluster;
pub(crate) mod embed;
#[cfg(test)]
mod evaluation;
pub(crate) mod naming;
pub(crate) mod update;

/// Topic phrases an annotated chat names on average.
const PHRASES_PER_CHAT: u64 = 7;
/// Characters a phrase or a named topic takes in a request.
const PHRASE_CHARACTERS: u64 = 32;
const TOPIC_CHARACTERS: u64 = 140;
/// Characters a token stands for in the estimate.
const CHARACTERS_PER_TOKEN: u64 = 4;
/// Topics listed at most.
const LISTED: u32 = 5000;

pub(super) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::post;
    aide::axum::ApiRouter::new().api_route("/v1/topics", post(list))
}

/// How the group's topics stand: counted from what is kept, and whether
/// this service can embed.
pub(crate) async fn status(
    app: &App,
    group: &str,
    model: Option<&str>,
) -> Result<Status, AppError> {
    let (models, execution) = app.store.embedding();
    let unavailable = embed::Embedder::of(models, execution).err();
    let history = app.store.history();
    let wanted = history.wanted_topic_phrases(group).await?;
    let stored = history.stored_topics(group, false).await?;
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
        Some(model) => update::needs_rebuild(&stored, model, unplaced, phrases - unplaced),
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

/// What a run that sends `chats` would do of topics: an upper bound, as if
/// none of its new phrases joined a topic and no base topic kept its name.
/// `rebuild` is false for a run that may only place phrases.
pub(crate) async fn estimate(
    app: &App,
    group: &str,
    model: &str,
    chats: u64,
    rebuild: bool,
) -> Result<Estimate, AppError> {
    let status = status(app, group, None).await?;
    let mut estimate = Estimate {
        phrases: status.phrases,
        unplaced: status.unplaced,
        expected: chats * PHRASES_PER_CHAT / 2,
        unavailable: status.unavailable,
        ..Estimate::default()
    };
    if estimate.unavailable.is_some() || !rebuild {
        return Ok(estimate);
    }
    let stored = app.store.history().stored_topics(group, false).await?;
    let unplaced = usize::try_from(estimate.unplaced + estimate.expected).unwrap_or(usize::MAX);
    let placed = usize::try_from(estimate.phrases - estimate.unplaced).unwrap_or(0);
    estimate.rebuild = update::needs_rebuild(&stored, model, unplaced, placed);
    if !estimate.rebuild {
        return Ok(estimate);
    }
    let overhead = |instructions: &str, schema: schemars::Schema| {
        count(instructions.len() + serde_json::to_string(&schema).map_or(0, |s| s.len()))
    };
    let phrases = estimate.phrases + estimate.expected;
    let base = phrases.div_ceil(count(build::BASE_SIZE));
    let naming_requests = base.div_ceil(count(naming::PER_REQUEST));
    let shown = count(naming::PER_REQUEST * (naming::INSIDE + naming::NEARBY)) * PHRASE_CHARACTERS;
    estimate.requests = naming_requests;
    estimate.topics = base;
    estimate.input_tokens = naming_requests
        * (overhead(naming::NAMING, naming::naming_schema()) + shown)
            .div_ceil(CHARACTERS_PER_TOKEN);
    estimate.output_tokens = naming_requests * naming::NAMING_OUTPUT;
    let mut below = base;
    for target in build::targets(usize::try_from(base).unwrap_or(usize::MAX)) {
        let neighbourhoods = below.div_ceil(count(build::NEIGHBOURHOOD));
        let grouped = overhead(naming::GROUPING, naming::grouping_schema());
        estimate.requests += neighbourhoods;
        estimate.topics += count(target);
        estimate.input_tokens +=
            (neighbourhoods * grouped + below * TOPIC_CHARACTERS).div_ceil(CHARACTERS_PER_TOKEN);
        estimate.output_tokens += below * naming::GROUPING_OUTPUT_PER_TOPIC;
        below = count(target);
    }
    Ok(estimate)
}

fn count(value: usize) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}

/// The topics of the chats a scope selects, broadest first, and how the
/// group's topics stand.
async fn list(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Request>, JsonRejection>,
) -> Result<Json<Topics>, ApiError> {
    let input = json(input)?;
    let model = app.annotations.model(&identity.group_id).map(str::to_owned);
    let status = status(&app, &identity.group_id, model.as_deref()).await?;
    let result = app
        .store
        .history()
        .analyze(
            &identity,
            &crate::analytics::nodes(&app, &identity),
            &analytics::Query {
                nodes: input.nodes,
                selection: input.scope,
                sql: "SELECT topic_id,level,parent_id,title,description,chats,phrases FROM topics
                      ORDER BY level DESC,chats DESC,topic_id"
                    .into(),
                parameters: BTreeMap::new(),
                limits: analytics::Limits {
                    max_rows: LISTED,
                    max_bytes: 4 * 1024 * 1024,
                    timeout_ms: 30_000,
                },
            },
        )
        .await?;
    let text = |value: &Scalar| match value {
        Scalar::Text(text) => Some(text.clone()),
        _ => None,
    };
    let number = |value: &Scalar| match value {
        Scalar::Integer(value) => u64::try_from(*value).unwrap_or(0),
        _ => 0,
    };
    let topics = result
        .rows
        .iter()
        .filter_map(|row| {
            let [id, level, parent, title, description, chats, phrases] = row.as_slice() else {
                return None;
            };
            Some(Topic {
                id: text(id)?,
                level: u32::try_from(number(level)).unwrap_or(0),
                parent_id: text(parent),
                title: text(title),
                description: text(description),
                chats: number(chats),
                phrases: number(phrases),
            })
        })
        .collect();
    Ok(Json(Topics { status, topics }))
}

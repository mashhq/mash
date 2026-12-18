//! Topics: the group's chats grouped by the topic phrases their latest
//! annotations name, built where annotation runs (this service) at the end
//! of each run, with the same model service, opt-in and limits; see
//! `update` for when and how, and `build` for what Mash took from Clio.
//! The route lists them for the dashboard and agents; SQL reads them
//! through the `topics`, `chat_topics` and `topic_phrases` views.
use crate::{ApiError, App, AppError, Identity, json};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_history::history::TopicKind;
use mash_history::history::analytics::{self, Scalar};
use mash_protocol::shared::protocol::topics::{Request, Subject, Topic, Topics};
use std::collections::BTreeMap;

pub(crate) mod build;
pub(crate) mod cluster;
mod dialogue_build;
pub(crate) mod embed;
mod estimate;
mod keywords;
pub(crate) mod maintenance;
use estimate::status as status_of;
pub(crate) use estimate::{estimate, status};
#[cfg(test)]
mod evaluation;
pub(crate) mod merging;
pub(crate) mod naming;
pub(crate) mod recipe;
pub(crate) mod subjects;
pub(crate) mod update;

/// Topics listed at most.
const LISTED: u32 = 5000;

pub(super) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::post;
    aide::axum::ApiRouter::new().api_route("/v1/topics", post(list))
}

/// Rows of one SQL statement over the chats a scope selects.
async fn rows(
    app: &App,
    identity: &Identity,
    input: &Request,
    sql: &str,
) -> Result<Vec<Vec<Scalar>>, AppError> {
    Ok(app
        .store
        .history()
        .analyze(
            identity,
            &crate::analytics::nodes(app, identity),
            &analytics::Query {
                nodes: input.nodes.clone(),
                selection: input.scope.clone(),
                sql: sql.into(),
                parameters: BTreeMap::new(),
                limits: analytics::Limits {
                    max_rows: LISTED,
                    max_bytes: 4 * 1024 * 1024,
                    timeout_ms: 30_000,
                },
            },
        )
        .await?
        .rows)
}

fn text(value: &Scalar) -> Option<String> {
    match value {
        Scalar::Text(text) => Some(text.clone()),
        _ => None,
    }
}

fn number(value: &Scalar) -> u64 {
    match value {
        Scalar::Integer(value) => u64::try_from(*value).unwrap_or(0),
        _ => 0,
    }
}

/// The topics of the chats a scope selects, broadest first, and their
/// subjects, most named first, with how each stands.
async fn list(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Request>, JsonRejection>,
) -> Result<Json<Topics>, ApiError> {
    let input = json(input)?;
    let group = &identity.group_id;
    let model = app.annotations.model(group).map(str::to_owned);
    let status = status(&app, group, model.as_deref(), TopicKind::Topic).await?;
    let subject_status = status_of(&app, group, model.as_deref(), TopicKind::Subject).await?;
    let topics = rows(
        &app,
        &identity,
        &input,
        "SELECT topic_id,level,parent_id,title,description,chats,phrases FROM topics
         ORDER BY level DESC,chats DESC,topic_id",
    )
    .await?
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
    let subjects = rows(
        &app,
        &identity,
        &input,
        "SELECT subject_id,subject,chats,mentions,variants FROM subjects
         ORDER BY chats DESC,mentions DESC,subject_id",
    )
    .await?
    .iter()
    .filter_map(|row| {
        let [id, title, chats, mentions, variants] = row.as_slice() else {
            return None;
        };
        Some(Subject {
            id: text(id)?,
            title: text(title),
            chats: number(chats),
            mentions: number(mentions),
            variants: text(variants)
                .map_or_default(|all| all.split(" | ").map(str::to_owned).collect()),
        })
    })
    .collect();
    Ok(Json(Topics {
        status,
        topics,
        subject_status,
        subjects,
    }))
}

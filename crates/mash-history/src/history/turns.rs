use super::database;
use super::derivation::{Input, Inputs};
use super::derived::Table;
use crate::{
    AppError,
    ingest::turns::{self, Boundary, Source},
    shared::server::Identity,
};
use sqlx::PgConnection;
use std::collections::HashMap;
use tracing::Instrument as _;

#[derive(serde::Serialize)]
struct Wanted {
    id: String,
    chat_id: String,
    revision: String,
    boundary: &'static str,
    closed: bool,
    created_at: Option<i64>,
    updated_at: Option<i64>,
}

pub(super) struct Prepared {
    wanted: Vec<serde_json::Value>,
    pub(super) members: HashMap<String, String>,
}

/// Turn identity and revision use the same pure derivation as migrated history.
#[tracing::instrument(name = "history_prepare_turns", skip_all)]
pub(super) async fn prepare(chat_id: &str, messages: &Inputs) -> Result<Prepared, AppError> {
    let input = messages.clone();
    let chat = chat_id.to_owned();
    crate::blocking(move || compute(&chat, &input)).await
}

fn compute(chat_id: &str, messages: &[Input]) -> Result<Prepared, AppError> {
    let derived = extract(chat_id, messages)?;
    let mut wanted = Vec::with_capacity(derived.len());
    // A later turn's claim on a message wins, as when each turn was written
    // over the one before.
    let mut members = HashMap::new();
    for turn in derived {
        let mut dates: Option<(i64, i64)> = None;
        let boundary = match turn.boundary {
            Boundary::Start => "start",
            Boundary::UserReply => "user_reply",
            Boundary::Branch => "branch",
            Boundary::Orphan => "orphan",
        };
        for index in turn.members() {
            let message = &messages[index];
            if let Some(at) = message.created_at {
                dates = Some(dates.map_or((at, at), |(first, last)| (first.min(at), last.max(at))));
            }
            members.insert(message.id.clone(), turn.id.clone());
        }
        wanted.push(Wanted {
            id: turn.id,
            chat_id: chat_id.to_owned(),
            revision: turn.revision,
            boundary,
            closed: turn.closed,
            created_at: dates.map(|(first, _)| first),
            updated_at: dates.map(|(_, last)| last),
        });
    }
    let wanted = wanted
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| AppError::internal("could not encode a turn"))?;
    Ok(Prepared { wanted, members })
}

#[tracing::instrument(name = "history_derive_turns", skip_all)]
pub(super) async fn derive(
    connection: &mut PgConnection,
    identity: &Identity,
    chat_id: &str,
    messages: &Inputs,
    assigned: Option<Prepared>,
) -> Result<HashMap<String, String>, AppError> {
    let update_membership = assigned.is_none();
    let Prepared { wanted, members } = match assigned {
        Some(prepared) => prepared,
        None => prepare(chat_id, messages).await?,
    };
    super::derived::write(connection, identity, Table::Turns, chat_id, wanted).await?;
    // The derivation has every retained message, including messages whose
    // prior turn membership must now be cleared. Compare it in PostgreSQL.
    if update_membership && !messages.is_empty() {
        let (ordinals, turns): (Vec<_>, Vec<_>) = messages
            .iter()
            .map(|message| {
                (
                    message.ordinal,
                    members.get(&message.id).map(String::as_str),
                )
            })
            .unzip();
        sqlx::query("UPDATE mash.messages m SET turn_id=v.turn_id FROM unnest($4::bigint[],$5::text[]) v(ordinal,turn_id) WHERE m.group_id=$1 AND m.node_id=$2 AND m.chat_id=$3 AND m.ordinal=v.ordinal AND m.turn_id IS DISTINCT FROM v.turn_id")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat_id)
            .bind(&ordinals)
            .bind(&turns)
            .execute(&mut *connection)
            .instrument(tracing::info_span!("history_write_turn_membership", messages = ordinals.len()))
            .await
            .map_err(database)?;
    }
    Ok(members)
}

fn extract(chat_id: &str, messages: &[Input]) -> Result<Vec<turns::Turn>, AppError> {
    let positions = messages
        .iter()
        .map(|message| (message.id.as_str(), message.ordinal))
        .collect::<HashMap<_, _>>();
    let roles = messages
        .iter()
        .map(|message| crate::role::Role::from(message.role.as_str()))
        .collect::<Vec<_>>();
    let sources = messages
        .iter()
        .zip(&roles)
        .map(|(message, role)| {
            let parent = match message.context_parent.as_deref() {
                None => None,
                Some("") => Some(-1),
                Some(parent) => Some(
                    *positions
                        .get(parent)
                        .filter(|ordinal| **ordinal < message.ordinal)
                        .ok_or_else(|| {
                            AppError::usage(
                                "message parent must precede its child in the same chat",
                            )
                        })?,
                ),
            };
            Ok(Source {
                id: &message.id,
                ordinal: message.ordinal,
                role,
                projection: &message.projection,
                context_parent: parent,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    Ok(turns::extract(chat_id, &sources))
}

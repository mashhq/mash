use super::database;
use super::derived::Table;
use crate::{
    AppError,
    shared::server::Identity,
    silver::turns::{self, Boundary, Source},
};
use sqlx::PgConnection;
use std::collections::HashMap;

#[derive(sqlx::FromRow)]
struct Message {
    id: String,
    ordinal: i64,
    role: String,
    #[sqlx(try_from = "super::value::Utf8")]
    projection: String,
    context_parent: Option<String>,
    created_at: Option<i64>,
}

struct Timed {
    id: String,
    created_at: Option<i64>,
}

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

/// One chat's messages in order. Archive import runs this for every chat inside
/// one transaction, where its plan follows that transaction's statistics.
pub(super) const MESSAGES: &str = "SELECT id,ordinal,role,projection,context_parent,created_at FROM mash.message_details WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 ORDER BY ordinal";

/// Turn identity and revision use the same pure derivation as migrated history.
pub(super) async fn derive(
    connection: &mut PgConnection,
    identity: &Identity,
    chat_id: &str,
) -> Result<(), AppError> {
    let messages = sqlx::query_as::<_, Message>(MESSAGES)
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat_id)
        .fetch_all(&mut *connection)
        .await
        .map_err(database)?;
    let chat = chat_id.to_owned();
    let (derived, messages) = crate::blocking(move || prepare(&chat, messages)).await?;
    let mut wanted = Vec::with_capacity(derived.len());
    // A later turn's claim on a message wins, as when each turn was written
    // over the one before.
    let mut members = HashMap::new();
    for turn in derived {
        let times = turn
            .members()
            .filter_map(|index| messages[index].created_at)
            .collect::<Vec<_>>();
        let boundary = match turn.boundary {
            Boundary::Start => "start",
            Boundary::UserReply => "user_reply",
            Boundary::Branch => "branch",
            Boundary::Orphan => "orphan",
        };
        for index in turn.members() {
            members.insert(messages[index].id.clone(), turn.id.clone());
        }
        wanted.push(Wanted {
            id: turn.id.clone(),
            chat_id: chat_id.to_owned(),
            revision: turn.revision.clone(),
            boundary,
            closed: turn.closed,
            created_at: times.iter().min().copied(),
            updated_at: times.iter().max().copied(),
        });
    }
    let wanted = wanted
        .iter()
        .map(serde_json::to_value)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| AppError::internal("could not encode a turn"))?;
    super::derived::write(connection, identity, Table::Turns, chat_id, wanted).await?;
    // Only messages whose turn changed are written.
    let stored: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT id,turn_id FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat_id)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    let (ids, turns): (Vec<String>, Vec<Option<String>>) = stored
        .into_iter()
        .filter_map(|(id, stored)| {
            let wanted = members.remove(&id);
            (wanted != stored).then_some((id, wanted))
        })
        .unzip();
    if !ids.is_empty() {
        sqlx::query("UPDATE mash.messages m SET turn_id=v.turn_id FROM unnest($4::text[],$5::text[]) v(id,turn_id) WHERE m.group_id=$1 AND m.node_id=$2 AND m.chat_id=$3 AND m.id=v.id")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat_id)
            .bind(&ids)
            .bind(&turns)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    Ok(())
}

fn prepare(
    chat_id: &str,
    messages: Vec<Message>,
) -> Result<(Vec<turns::Turn>, Vec<Timed>), AppError> {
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
    let derived = turns::extract(chat_id, &sources);
    let members = messages
        .into_iter()
        .map(|message| Timed {
            id: message.id,
            created_at: message.created_at,
        })
        .collect();
    Ok((derived, members))
}

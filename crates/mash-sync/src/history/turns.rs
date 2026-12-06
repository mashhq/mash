use super::database;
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

struct Member {
    id: String,
    created_at: Option<i64>,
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
    sqlx::query(
        "UPDATE mash.messages SET turn_id=NULL WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat_id)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    sqlx::query("DELETE FROM mash.turns WHERE group_id=$1 AND node_id=$2 AND chat_id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(chat_id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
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
        sqlx::query("INSERT INTO mash.turns(group_id,node_id,id,chat_id,revision,boundary,closed,created_at,updated_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&turn.id).bind(chat_id)
            .bind(&turn.revision).bind(boundary).bind(turn.closed).bind(times.iter().min().copied()).bind(times.iter().max().copied())
            .execute(&mut *connection).await.map_err(database)?;
        let members = turn
            .members()
            .map(|index| messages[index].id.clone())
            .collect::<Vec<_>>();
        sqlx::query("UPDATE mash.messages SET turn_id=$4 WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id=ANY($5)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(chat_id).bind(&turn.id).bind(members)
            .execute(&mut *connection).await.map_err(database)?;
    }
    Ok(())
}

fn prepare(
    chat_id: &str,
    messages: Vec<Message>,
) -> Result<(Vec<turns::Turn>, Vec<Member>), AppError> {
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
        .map(|message| Member {
            id: message.id,
            created_at: message.created_at,
        })
        .collect();
    Ok((derived, members))
}

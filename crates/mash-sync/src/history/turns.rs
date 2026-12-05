use super::{database, reading};
use crate::{
    AppError,
    shared::server::Identity,
    silver::turns::{self, Boundary, Source},
};
use sqlx::PgConnection;
use std::collections::HashMap;

/// Turn identity and revision use the same pure derivation as migrated history.
pub(super) async fn derive(
    connection: &mut PgConnection,
    identity: &Identity,
    chat_id: &str,
) -> Result<(), AppError> {
    let messages = reading::messages(connection, identity, chat_id).await?;
    let positions = messages
        .iter()
        .map(|message| (message.id.as_str(), message.ordinal))
        .collect::<HashMap<_, _>>();
    let sources = messages
        .iter()
        .map(|message| {
            let parent = match message.context.parent() {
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
                role: &message.role,
                projection: &message.projection,
                context_parent: parent,
            })
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    let derived = turns::extract(chat_id, &sources);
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

use super::{Head, HistoryStore, database, token};
use crate::shared::protocol::{ChatRecord, MessageRecord};
use crate::{AppError, shared::server::Identity};
use sqlx::{PgConnection, types::Json};
use tracing::Instrument as _;

mod chat;
#[cfg(test)]
mod cost_tests;
mod message;
#[cfg(test)]
pub(super) mod tests;

pub use chat::Written;
pub(crate) use chat::{ChatWrite, begin as begin_chat};
pub(super) use chat::{PreparedInput, RowPreparation};

impl HistoryStore {
    pub async fn admit(&self, identity: &Identity) -> Result<(), AppError> {
        crate::shared::validation::valid_id(&identity.group_id)?;
        crate::shared::validation::valid_id(&identity.node_id)?;
        sqlx::query("INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES ($1,$2,$3,$4) ON CONFLICT(group_id,node_id) DO NOTHING")
            .bind(&identity.group_id).bind(&identity.node_id).bind(token()?).bind(token()?)
            .execute(&self.pool).await.map_err(database)?;
        Ok(())
    }

    pub async fn retire(&self, identity: &Identity) -> Result<(), AppError> {
        // Deleting the machine cascades through all of its history.
        let mut transaction = self.write_bulk(identity).await?;
        // The machine's record writers too: deleting the machine deletes the
        // row their lock is on.
        super::locks::lock_records(&mut transaction, identity, Vec::new()).await?;
        super::projects::lookup::lock(&mut transaction, &identity.group_id).await?;
        sqlx::query("DELETE FROM mash.machines WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .execute(&mut *transaction)
            .await
            .map_err(database)?;
        sqlx::query(
            "INSERT INTO mash.machines(group_id,node_id,instance,record_owner) VALUES($1,$2,$3,$4)",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(token()?)
        .bind(token()?)
        .execute(&mut *transaction)
        .await
        .map_err(database)?;
        super::projects::prune(&mut transaction, &identity.group_id).await?;
        transaction.commit().await.map_err(database)?;
        self.reset_statements().await
    }

    pub async fn check_in(&self, identity: &Identity) -> Result<(), AppError> {
        let mut transaction = self.write(identity).await?;
        let head = sqlx::query_scalar::<_, Option<Json<Head>>>(
            "SELECT head FROM mash.machines WHERE group_id=$1 AND node_id=$2",
        )
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(database)?;
        if let Some(Json(mut head)) = head {
            head.last_synced_at = Some(crate::history::now());
            put_head(&mut transaction, identity, &head).await?;
        }
        transaction.commit().await.map_err(database)
    }
}

pub(super) async fn put_head(
    connection: &mut PgConnection,
    identity: &Identity,
    head: &Head,
) -> Result<(), AppError> {
    sqlx::query("UPDATE mash.machines SET instance=$3,revision=$4,version=$5,head=$6 WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&head.instance)
        .bind(head.revision).bind(&head.version).bind(Json(head))
        .execute(connection).await.map_err(database)?;
    Ok(())
}

/// Replace one chat inside the caller's machine-locked history transaction.
/// The caller commits its operation receipt in that same transaction.
pub async fn replace_chat(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
    messages: &[MessageRecord],
) -> Result<Written, AppError> {
    let Some(mut write) = begin_chat(connection, identity, chat).await? else {
        return Ok(Written::default());
    };
    // Boxed to keep the writer's state out of every caller's future.
    for message in messages {
        Box::pin(write.message(connection, identity, chat, message)).await?;
    }
    Box::pin(write.finish(connection, identity, chat)).await
}

/// Derive everything that depends on the chat's stored messages, writing
/// only what differs from what is stored.
async fn derive(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
    fingerprint: &str,
    messages: &super::derivation::Inputs,
    assigned_turns: Option<super::turns::Prepared>,
) -> Result<(), AppError> {
    derive_rows(
        connection,
        identity,
        &chat.id,
        chat.provider,
        messages,
        assigned_turns,
    )
    .await?;
    sqlx::query("UPDATE mash.chats SET fingerprint=$4 WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat.id)
        .bind(fingerprint)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    // A folder seen under a new address may be a renamed repository.
    super::projects::chat(connection, identity, &chat.id).await
}

/// Turns, tool rows, references, sessions, activity spans and the analytical
/// projection, from the chat's messages, written by difference.
#[tracing::instrument(name = "history_derive_chat_rows", skip_all)]
async fn derive_rows(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    provider: crate::provider::Provider,
    messages: &super::derivation::Inputs,
    assigned_turns: Option<super::turns::Prepared>,
) -> Result<(), AppError> {
    let turns = super::turns::derive(connection, identity, chat, messages, assigned_turns).await?;
    super::references::derive(connection, identity, chat, messages).await?;
    // Boxed to keep the tool derivation's state out of every writer's future.
    let runs = Box::pin(super::tool_activity::derive(
        connection, identity, chat, provider, messages, &turns,
    ))
    .await?;
    super::activity::derive(connection, identity, chat, messages, &turns, &runs).await?;
    write_analytics_rows(connection, identity, chat).await
}

#[tracing::instrument(name = "history_write_analytics_rows", skip_all)]
async fn write_analytics_rows(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    for (index, statement) in include_str!("writing_analytics.sql")
        .split(";\n\n")
        .enumerate()
    {
        sqlx::query(statement)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .execute(&mut *connection)
            .instrument(tracing::info_span!("history_analytics_statement", index))
            .await
            .map_err(database)?;
    }
    Ok(())
}

/// Derive a stored chat again from what is stored. A chat written by
/// difference is already derived: this must change nothing.
#[cfg(test)]
pub(super) async fn derive_stored(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    provider: crate::provider::Provider,
) -> Result<(), AppError> {
    let messages = super::derivation::read(connection, identity, chat).await?;
    derive_rows(connection, identity, chat, provider, &messages, None).await
}

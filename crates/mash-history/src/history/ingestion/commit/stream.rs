use crate::history::writing::{self, PreparedMessage};
use crate::{
    AppError,
    history::database,
    provider::Provider,
    shared::{protocol::ChatRecord, server::Identity},
};
use futures_util::{Stream, TryStreamExt};
use mash_ingest::{
    NormalizedMessage,
    claude::Reading,
    messages::{Builder, Messages},
};
use sqlx::{PgConnection, types::Json};
use tracing::Instrument as _;

#[derive(sqlx::FromRow)]
struct ClaudeRow {
    message: Json<NormalizedMessage>,
    parent_id: Option<String>,
    lineage_id: Option<String>,
    interpretation_version: i32,
}

#[tracing::instrument(name = "history_read_source_messages", skip_all)]
pub(super) async fn read(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    provider: Provider,
    selected: &str,
) -> Result<Messages, AppError> {
    if provider == Provider::ClaudeCode {
        return read_claude(connection, identity, chat).await;
    }
    // The caller selected the contribution for this chat in this transaction.
    // Read it in ordinal order using the source message primary key.
    let rows = sqlx::query_scalar::<_, Json<NormalizedMessage>>(
        "SELECT message FROM mash.source_messages
         WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4
         ORDER BY ordinal",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(provider.as_str())
    .bind(selected)
    .fetch(connection);
    collect(rows, |mut receiver| {
        let mut builder = Builder::default();
        while let Some(message) = receiver.blocking_recv() {
            builder.push(message.0)?;
        }
        builder.finish()
    })
    .await
}

async fn read_claude(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<Messages, AppError> {
    let rows = sqlx::query_as::<_, ClaudeRow>(
        "SELECT m.message,l.parent_id,l.message_id AS lineage_id,c.interpretation_version
         FROM mash.source_contributions c
         JOIN mash.source_messages m USING (group_id,node_id,provider,source_key)
         LEFT JOIN mash.source_lineage l USING (group_id,node_id,provider,source_key,message_id)
         WHERE c.group_id=$1 AND c.node_id=$2 AND c.chat_id=$3 AND c.provider=$4
         ORDER BY m.ordinal,m.message_id,m.source_key",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(chat)
    .bind(Provider::ClaudeCode.as_str())
    .fetch(connection);
    collect(rows, |mut receiver| {
        let current = i64::from(mash_ingest::certificate::interpretation_version(
            Provider::ClaudeCode,
        ));
        let readings = std::iter::from_fn(|| receiver.blocking_recv()).map(|row| {
            if row.lineage_id.is_none() {
                return Err(AppError::usage("Claude message has no lineage"));
            }
            let reading = if i64::from(row.interpretation_version) == current {
                Reading::Current
            } else {
                Reading::Earlier
            };
            Ok((row.message.0, row.parent_id, reading))
        });
        mash_ingest::claude::reconcile_readings(readings).map(|(messages, _)| messages)
    })
    .await
}

/// Keep PostgreSQL I/O async and perform spool writes on a blocking worker.
async fn collect<T: Send + 'static>(
    mut rows: impl Stream<Item = Result<T, sqlx::Error>> + Unpin,
    build: impl FnOnce(tokio::sync::mpsc::Receiver<T>) -> Result<Messages, AppError> + Send + 'static,
) -> Result<Messages, AppError> {
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let worker = tokio::task::spawn_blocking(move || build(receiver));
    let sent = async {
        while let Some(row) = rows.try_next().await.map_err(database)? {
            sender
                .send(row)
                .await
                .map_err(|_| AppError::internal("source reconciliation stopped"))?;
        }
        Ok::<(), AppError>(())
    }
    .await;
    drop(rows);
    drop(sender);
    let messages = worker
        .await
        .map_err(|_| AppError::internal("source reconciliation worker failed"))??;
    sent?;
    Ok(messages)
}

#[tracing::instrument(name = "history_write_canonical_messages", skip_all)]
pub(super) async fn write(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
    messages: Messages,
) -> Result<(), AppError> {
    let Some(mut write) = writing::begin_chat(connection, identity, chat).await? else {
        return Ok(());
    };
    let (sender, mut receiver) = tokio::sync::mpsc::channel(4);
    let id = chat.id.clone();
    let fresh_chat = write.fresh_chat_has_nul();
    let prepare_span = tracing::info_span!(
        "history_prepare_message_rows",
        fresh_chat = fresh_chat.is_some()
    );
    let worker = tokio::task::spawn_blocking(move || {
        let _entered = prepare_span.enter();
        for message in messages.into_rows()? {
            let message = super::reconcile::canonical(&id, message?);
            let prepared = message
                .as_ref()
                .ok()
                .and_then(|message| fresh_chat.map(|nul| PreparedMessage::new(&id, nul, message)));
            if sender.blocking_send((message, prepared)).is_err() {
                break;
            }
        }
        Ok::<(), AppError>(())
    });
    let written = async {
        while let Some((message, prepared)) = receiver.recv().await {
            let message = message?;
            super::reconcile::validate_blobs(connection, identity, std::slice::from_ref(&message))
                .await?;
            if let Some(prepared) = prepared.transpose()? {
                write
                    .fresh_message(connection, identity, &message, &prepared)
                    .await?;
            } else {
                write.message(connection, identity, chat, &message).await?;
            }
        }
        Ok::<(), AppError>(())
    }
    .instrument(tracing::info_span!("history_write_message_rows"))
    .await;
    drop(receiver);
    worker
        .await
        .map_err(|_| AppError::internal("canonical message worker failed"))??;
    written?;
    write.finish(connection, identity, chat).await?;
    Ok(())
}

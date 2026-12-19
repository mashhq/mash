use crate::history::writing::{self, PreparedInput, RowPreparation};
use crate::{
    AppError,
    history::database,
    provider::Provider,
    shared::{
        protocol::{ChatRecord, MessageRecord},
        server::Identity,
    },
};
use futures_util::{Stream, TryStreamExt};
use mash_ingest::{
    NormalizedMessage,
    claude::Reading,
    messages::{Builder, Messages},
};
use sqlx::{PgConnection, types::Json};
use tokio::sync::mpsc;
use tracing::Instrument as _;

const HANDOFF_ROWS: usize = 32;
const HANDOFF_BYTES: usize = 512 * 1024;

struct PreparedRow {
    message: MessageRecord,
    input: PreparedInput,
}

type PreparedBatch = Vec<Result<PreparedRow, AppError>>;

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
    let (sender, mut receiver) = mpsc::channel(2);
    let id = chat.id.clone();
    let preparation = write.row_preparation();
    let prepare_span = tracing::info_span!("history_prepare_message_rows");
    let worker = tokio::task::spawn_blocking(move || {
        prepare_span.in_scope(|| prepare_batches(messages, &id, preparation, &sender))
    });
    let written = async {
        while let Some(batch) = receiver.recv().await {
            for entry in batch {
                let PreparedRow { message, input } = entry?;
                super::reconcile::validate_blobs(
                    connection,
                    identity,
                    std::slice::from_ref(&message),
                )
                .await?;
                write
                    .write_prepared(connection, identity, chat, &message, &input)
                    .await?;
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
    // Keep the batched write and derivation state out of the upload future.
    Box::pin(write.finish(connection, identity, chat)).await?;
    Ok(())
}

fn prepare_batches(
    messages: Messages,
    chat: &str,
    preparation: RowPreparation,
    sender: &mpsc::Sender<PreparedBatch>,
) -> Result<(), AppError> {
    let mut batch = Vec::with_capacity(HANDOFF_ROWS);
    let mut bytes = 0usize;
    for row in messages.into_rows()? {
        let size = row.as_ref().map_or(0, handoff_bytes);
        if !batch.is_empty()
            && (batch.len() == HANDOFF_ROWS || bytes.saturating_add(size) > HANDOFF_BYTES)
        {
            let batch = std::mem::replace(&mut batch, Vec::with_capacity(HANDOFF_ROWS));
            if sender.blocking_send(batch).is_err() {
                return Ok(());
            }
            bytes = 0;
        }
        let prepared = row.and_then(|row| {
            let message = super::reconcile::canonical(chat, row)?;
            let input = preparation.message(chat, &message)?;
            Ok(PreparedRow { message, input })
        });
        let failed = prepared.is_err();
        batch.push(prepared);
        bytes = bytes.saturating_add(size);
        if failed {
            break;
        }
    }
    if !batch.is_empty() {
        let _ = sender.blocking_send(batch);
    }
    Ok(())
}

fn handoff_bytes(message: &NormalizedMessage) -> usize {
    // Include the canonical and display text. A single larger message
    // travels on its own rather than enlarging the batch.
    let content = message.content.len();
    let projection = message.dialogue_text.as_ref().map_or(content, String::len);
    let attachments = message
        .attachments
        .iter()
        .map(crate::attachments::Source::retained_size)
        .sum::<usize>();
    1024usize.saturating_add(
        content
            .saturating_add(projection)
            .saturating_add(message.tools.retained_size())
            .saturating_add(attachments)
            .saturating_mul(2),
    )
}

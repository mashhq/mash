use crate::{
    AppError,
    history::database,
    provider::Provider,
    shared::{protocol::ChatRecord, server::Identity},
};
use futures_util::TryStreamExt;
use mash_silver::{
    NormalizedMessage,
    claude::Reading,
    messages::{Builder, Messages},
};
use sqlx::{PgConnection, types::Json};

type Contribution = Result<(NormalizedMessage, Option<String>, Reading), AppError>;

#[derive(sqlx::FromRow)]
struct Row {
    message: Json<NormalizedMessage>,
    parent_id: Option<String>,
    lineage_id: Option<String>,
    interpretation_version: i32,
}

/// A bounded channel keeps PostgreSQL I/O async while the existing message
/// spool and Claude reconciliation perform disk work on a blocking worker.
pub(super) async fn read(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    provider: Provider,
    selected: &str,
) -> Result<Messages, AppError> {
    let claude = provider == Provider::ClaudeCode;
    let (sender, mut receiver) = tokio::sync::mpsc::channel::<Contribution>(4);
    let worker = tokio::task::spawn_blocking(move || {
        let rows = std::iter::from_fn(|| receiver.blocking_recv());
        if claude {
            return mash_silver::claude::reconcile_readings(rows).map(|(messages, _)| messages);
        }
        let mut builder = Builder::default();
        for row in rows {
            builder.push(row?.0)?;
        }
        builder.finish()
    });
    let mut rows=sqlx::query_as::<_,Row>("SELECT m.message,l.parent_id,l.message_id AS lineage_id,c.interpretation_version FROM mash.source_messages m JOIN mash.source_contributions c ON c.group_id=m.group_id AND c.node_id=m.node_id AND c.provider=m.provider AND c.source_key=m.source_key LEFT JOIN mash.source_lineage l ON l.group_id=m.group_id AND l.node_id=m.node_id AND l.provider=m.provider AND l.source_key=m.source_key AND l.message_id=m.message_id WHERE c.group_id=$1 AND c.node_id=$2 AND c.chat_id=$3 AND ($4::text IS NULL OR c.source_key=$4) ORDER BY m.ordinal,m.message_id,m.source_key")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).bind((!claude).then_some(selected)).fetch(connection);
    let sent = async {
        while let Some(row) = rows.try_next().await.map_err(database)? {
            if claude && row.lineage_id.is_none() {
                return Err(AppError::usage("Claude message has no lineage"));
            }
            let reading = if i64::from(row.interpretation_version)
                == i64::from(mash_silver::certificate::INTERPRETATION_VERSION)
            {
                Reading::Current
            } else {
                Reading::Earlier
            };
            sender
                .send(Ok((row.message.0, row.parent_id, reading)))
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

pub(super) async fn write(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &ChatRecord,
    messages: Messages,
) -> Result<(), AppError> {
    let Some(mut fingerprint) =
        crate::history::writing::begin_chat(connection, identity, chat).await?
    else {
        return Ok(());
    };
    let (sender, mut receiver) = tokio::sync::mpsc::channel(4);
    let id = chat.id.clone();
    let worker = tokio::task::spawn_blocking(move || {
        for message in messages.into_rows()? {
            let message = super::reconcile::canonical(&id, message?);
            if sender.blocking_send(message).is_err() {
                break;
            }
        }
        Ok::<(), AppError>(())
    });
    let written = async {
        while let Some(message) = receiver.recv().await {
            let message = message?;
            super::reconcile::validate_blobs(connection, identity, std::slice::from_ref(&message))
                .await?;
            crate::history::writing::write_message(connection, identity, chat, &message).await?;
            fingerprint.push(&message)?;
        }
        Ok::<(), AppError>(())
    }
    .await;
    drop(receiver);
    worker
        .await
        .map_err(|_| AppError::internal("canonical message worker failed"))??;
    written?;
    crate::history::writing::finish_chat(connection, identity, chat, &fingerprint.finish()).await
}

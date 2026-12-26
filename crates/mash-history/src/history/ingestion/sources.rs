use super::scans;
use crate::history::value::JsonText;
use crate::{AppError, history::database, shared::server::Identity};
use mash_ingest::{
    NormalizedMessage,
    ingestion::{Command, MAX_CHUNK_MESSAGES, MAX_SOURCE_BYTES, chain::Chain},
};
use sqlx::{PgConnection, Postgres, QueryBuilder, types::Json};
use tracing::Instrument as _;

pub(super) async fn begin(
    connection: &mut PgConnection,
    identity: &Identity,
    command: &Command,
) -> Result<(), AppError> {
    let Command::BeginSource {
        scan,
        attempt,
        source,
        stamp,
        chat,
        base,
    } = command
    else {
        return Err(AppError::internal("not a source beginning"));
    };
    scans::verify(connection, identity, scan, source, stamp).await?;
    let mut chat = (**chat).clone();
    if let Some(delivery) = &mut chat.delivery {
        delivery.map_strings(|text| crate::redaction::private(text).into_owned());
        delivery.validate()?;
        if delivery.continued_from.as_deref() == Some(&chat.id) {
            return Err(AppError::usage("a chat cannot continue itself"));
        }
    }
    for text in [&mut chat.title, &mut chat.project, &mut chat.repository]
        .into_iter()
        .flatten()
    {
        crate::redaction::private_text(text);
    }
    let forgotten: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.tombstones WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND chat_id=$4)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&chat.id)
        .fetch_one(&mut *connection).await.map_err(database)?;
    let base_messages = base
        .as_ref()
        .map(|base| i64::try_from(base.messages))
        .transpose()
        .map_err(|_| AppError::usage("invalid ingestion source base"))?;
    sqlx::query("INSERT INTO mash.ingestion_attempts(group_id,node_id,id,scan_id,provider,source_key,stamp,metadata,chat_id,base_messages,base_chain,base_lineage) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).bind(scan).bind(source.provider.as_str()).bind(&source.key)
        .bind(Json(stamp)).bind((!forgotten).then_some(JsonText(&chat))).bind(&chat.id)
        .bind(base_messages).bind(base.as_ref().map(|base| &base.chain)).bind(base.as_ref().and_then(|base| base.lineage.as_ref())).execute(connection).await.map_err(database)?;
    Ok(())
}

pub(super) async fn messages(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    offset: u64,
    messages: &[NormalizedMessage],
) -> Result<(), AppError> {
    let staged: Option<i64> = sqlx::query_scalar(
        "SELECT messages FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(attempt)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database)?;
    if staged.and_then(|value| u64::try_from(value).ok()) != Some(offset) {
        return Err(AppError::usage(
            "source chunk offset does not match staged messages",
        ));
    }
    if offset.saturating_add(messages.len() as u64) > mash_ingest::ingestion::MAX_SOURCE_MESSAGES {
        return Err(AppError::usage("source message limit exceeded"));
    }
    let bytes = if discarded(connection, identity, attempt).await? {
        0
    } else {
        stage_messages(connection, identity, attempt, offset, messages).await?
    };
    budget(connection, identity, attempt, bytes).await?;
    sqlx::query("UPDATE mash.ingestion_attempts SET messages=messages+$4 WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt)
        .bind(i64::try_from(messages.len()).map_err(|_| AppError::usage("source message count exhausted"))?)
        .execute(connection).await.map_err(database)?;
    Ok(())
}

struct StagedMessage {
    ordinal: i64,
    id: String,
    encoded: String,
    attachments: Vec<String>,
    digest: String,
}

impl StagedMessage {
    fn prepare(ordinal: u64, message: &NormalizedMessage) -> Result<Self, AppError> {
        // The chain covers the message exactly as the client sent it.
        let digest = Chain::message_digest(message)?;
        let mut message = std::borrow::Cow::Borrowed(message);
        NormalizedMessage::mask_private(&mut message);
        if let Some(source) = &message.source {
            source.validate()?;
        }
        message.tools.validate()?;
        Ok(Self {
            ordinal: i64::try_from(ordinal)
                .map_err(|_| AppError::usage("source offset exhausted"))?,
            id: message.id.clone(),
            encoded: serde_json::to_string(&message)
                .map_err(|_| AppError::internal("encode source message"))?,
            attachments: crate::history::value::attachment_digests(&message)
                .into_iter()
                .map(str::to_owned)
                .collect(),
            digest,
        })
    }
}

async fn stage_messages(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    offset: u64,
    messages: &[NormalizedMessage],
) -> Result<u64, AppError> {
    // Keep staging buffers bounded when an upload contains large messages.
    const BATCH_BYTES: u64 = 16 * 1024 * 1024;
    let mut total = 0;
    let mut batch_bytes = 0;
    let mut rows = Vec::with_capacity(messages.len());
    for (index, message) in messages.iter().enumerate() {
        let row = StagedMessage::prepare(offset + index as u64, message)?;
        let bytes = row.encoded.len() as u64;
        if !rows.is_empty() && batch_bytes + bytes > BATCH_BYTES {
            insert_messages(connection, identity, attempt, std::mem::take(&mut rows)).await?;
            batch_bytes = 0;
        }
        rows.push(row);
        batch_bytes += bytes;
        total += bytes;
    }
    if !rows.is_empty() {
        insert_messages(connection, identity, attempt, rows).await?;
    }
    Ok(total)
}

async fn insert_messages(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    rows: Vec<StagedMessage>,
) -> Result<(), AppError> {
    let messages = rows.len();
    let mut query = QueryBuilder::<Postgres>::new(
        "INSERT INTO mash.ingestion_messages(group_id,node_id,attempt_id,ordinal,message_id,message,attachment_digests,digest) ",
    );
    query.push_values(rows, |mut bind, row| {
        bind.push_bind(&identity.group_id)
            .push_bind(&identity.node_id)
            .push_bind(attempt)
            .push_bind(row.ordinal)
            .push_bind(row.id)
            .push_bind(row.encoded)
            .push_unseparated("::json")
            .push_bind(row.attachments)
            .push_bind(row.digest);
    });
    query
        .build()
        .persistent(messages == MAX_CHUNK_MESSAGES)
        .execute(connection)
        .instrument(tracing::info_span!("history_stage_message_batch", messages))
        .await
        .map_err(database)?;
    Ok(())
}

async fn budget(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    bytes: u64,
) -> Result<(), AppError> {
    let result = sqlx::query("UPDATE mash.ingestion_attempts SET bytes=bytes+$4 WHERE group_id=$1 AND node_id=$2 AND id=$3 AND bytes+$4 <= $5")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt)
        .bind(i64::try_from(bytes).map_err(|_| AppError::usage("source byte limit exceeded"))?)
        .bind(i64::try_from(MAX_SOURCE_BYTES).map_err(|_| AppError::internal("invalid source limit"))?)
        .execute(connection).await.map_err(database)?;
    if result.rows_affected() != 1 {
        return Err(AppError::usage(
            "source byte limit exceeded or attempt missing",
        ));
    }
    Ok(())
}

pub(super) async fn attachment(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    metadata: &crate::attachments::Metadata,
    data: &str,
) -> Result<(), AppError> {
    use base64::Engine;
    if discarded(connection, identity, attempt).await? {
        return Ok(());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| AppError::usage("invalid attachment encoding"))?;
    // The upload validator checked digest, MIME metadata and credential masking.
    budget(connection, identity, attempt, bytes.len() as u64).await?;
    sqlx::query("INSERT INTO mash.ingestion_attachments(group_id,node_id,attempt_id,digest,content) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).bind(&metadata.digest).bind(bytes)
        .execute(connection).await.map_err(database)?;
    Ok(())
}

pub(super) async fn abort(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
) -> Result<(), AppError> {
    let result = sqlx::query(
        "DELETE FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(attempt)
    .execute(connection)
    .await
    .map_err(database)?;
    if result.rows_affected() != 1 {
        return Err(AppError::usage("source attempt does not exist"));
    }
    Ok(())
}

pub(super) async fn lineage(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    parents: &mash_ingest::claude::Lineage,
) -> Result<(), AppError> {
    if discarded(connection, identity, attempt).await? {
        return Ok(());
    }
    let bytes =
        serde_json::to_vec(parents).map_err(|_| AppError::internal("encode source lineage"))?;
    budget(connection, identity, attempt, bytes.len() as u64).await?;
    for (message, parent) in parents {
        sqlx::query("INSERT INTO mash.ingestion_lineage(group_id,node_id,attempt_id,message_id,parent_id) VALUES($1,$2,$3,$4,$5)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).bind(message).bind(parent)
            .execute(&mut *connection).await.map_err(database)?;
    }
    Ok(())
}

async fn discarded(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
) -> Result<bool, AppError> {
    sqlx::query_scalar("SELECT metadata IS NULL FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).fetch_optional(connection).await.map_err(database)?
        .ok_or_else(|| AppError::usage("source attempt does not exist"))
}

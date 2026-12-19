use crate::{AppError, history::database, shared::server::Identity};
use mash_ingest::ingestion::{Chat, Source, Stamp};
use sqlx::{FromRow, PgConnection, types::Json};

mod contribution;
mod reconcile;
mod stream;

#[derive(FromRow)]
pub(super) struct Attempt {
    pub(super) scan_id: String,
    pub(super) provider: String,
    pub(super) source_key: String,
    pub(super) stamp: Json<Stamp>,
    metadata: Option<Json<Chat>>,
    messages: i64,
    base_messages: Option<i64>,
    base_chain: Option<String>,
    base_lineage: Option<String>,
}

/// What a delta's base no longer matching tells the client; the commit is
/// rejected like any other, and the client sends the whole source.
pub(super) const STALE_BASE: &str =
    "the service no longer holds the source prefix this delta continues";

#[tracing::instrument(name = "history_commit_source", skip_all, fields(messages = count))]
pub(super) async fn source(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    count: u64,
) -> Result<(), AppError> {
    let staged = sqlx::query_as::<_, Attempt>("SELECT scan_id,provider,source_key,stamp,metadata,messages,base_messages,base_chain,base_lineage FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).fetch_optional(&mut *connection).await.map_err(database)?
        .ok_or_else(|| AppError::usage("source attempt does not exist"))?;
    if u64::try_from(staged.messages).ok() != Some(count) {
        return Err(AppError::usage(
            "source commit count differs from staged messages",
        ));
    }
    let source = Source {
        provider: staged
            .provider
            .parse()
            .map_err(|_| AppError::database_data("invalid source provider"))?,
        key: staged.source_key,
    };
    super::scans::verify(
        connection,
        identity,
        &staged.scan_id,
        &source,
        &staged.stamp,
    )
    .await?;
    let Some(metadata) = staged.metadata else {
        remove(connection, identity, &source, Some(&staged.stamp)).await?;
        super::scans::seen(connection, identity, &staged.scan_id, &source.key, false).await?;
        return super::sources::abort(connection, identity, attempt).await;
    };
    let base = staged
        .base_messages
        .zip(staged.base_chain)
        .map(|(messages, chain)| contribution::Base { messages, chain });
    if let Some(base) = &base
        && !contribution::holds(
            connection,
            identity,
            &source,
            &metadata.id,
            staged.stamp.interpretation_version,
            base,
        )
        .await?
    {
        return Err(AppError::usage(STALE_BASE));
    }
    if base
        .as_ref()
        .map_or(0, |base| base.messages)
        .saturating_add(staged.messages)
        > i64::try_from(mash_ingest::ingestion::MAX_SOURCE_MESSAGES).unwrap_or(i64::MAX)
    {
        return Err(AppError::usage("source message limit exceeded"));
    }
    let previous: Option<Option<String>> = sqlx::query_scalar("SELECT chat_id FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&staged.provider).bind(&source.key)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    // Kept in place, so its stored messages and lineage are kept or replaced
    // by difference rather than dropped with it.
    sqlx::query("INSERT INTO mash.source_contributions(group_id,node_id,provider,source_key,chat_id,metadata,stamp,modified_ns,interpretation_version) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT(group_id,node_id,provider,source_key) DO UPDATE SET chat_id=EXCLUDED.chat_id,metadata=EXCLUDED.metadata,stamp=EXCLUDED.stamp,modified_ns=EXCLUDED.modified_ns,interpretation_version=EXCLUDED.interpretation_version")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&staged.provider).bind(&source.key).bind(&metadata.id)
        .bind(crate::history::value::JsonText(&metadata.0)).bind(&staged.stamp).bind(staged.stamp.modified_ns).bind(i64::from(staged.stamp.interpretation_version))
        .execute(&mut *connection).await.map_err(database)?;
    contribution::messages(connection, identity, attempt, &source, base.as_ref()).await?;
    contribution::lineage(
        connection,
        identity,
        attempt,
        &source,
        staged.base_lineage.as_deref().filter(|_| base.is_some()),
    )
    .await?;
    sqlx::query("INSERT INTO mash.attachments(group_id,node_id,digest,content) SELECT group_id,node_id,digest,content FROM mash.ingestion_attachments WHERE group_id=$1 AND node_id=$2 AND attempt_id=$3 ON CONFLICT DO NOTHING")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).execute(&mut *connection).await.map_err(database)?;
    // Its staging, copied above, goes before the chat is written: writing
    // the chat ends by taking the group's lock (`projects::chat`), which
    // every record write in the group also takes, so nothing as long as
    // deleting a large source's staged rows may follow it.
    super::sources::abort(connection, identity, attempt).await?;
    reconcile::chat(connection, identity, &metadata.id).await?;
    if let Some(previous) = previous.flatten().filter(|id| id != &metadata.id) {
        reconcile::chat(connection, identity, &previous).await?;
    }
    super::scans::seen(connection, identity, &staged.scan_id, &source.key, false).await
}

pub(super) async fn remove(
    connection: &mut PgConnection,
    identity: &Identity,
    source: &Source,
    stamp: Option<&Stamp>,
) -> Result<bool, AppError> {
    let chat: Option<Option<String>> = sqlx::query_scalar("DELETE FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4 RETURNING chat_id")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    if let Some(stamp) = stamp {
        sqlx::query("INSERT INTO mash.source_contributions(group_id,node_id,provider,source_key,stamp,modified_ns,interpretation_version) VALUES($1,$2,$3,$4,$5,$6,$7)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
            .bind(Json(stamp)).bind(stamp.modified_ns).bind(i64::from(stamp.interpretation_version))
            .execute(&mut *connection).await.map_err(database)?;
    }
    if let Some(chat) = chat.flatten() {
        reconcile::chat(connection, identity, &chat).await?;
        return Ok(true);
    }
    Ok(false)
}

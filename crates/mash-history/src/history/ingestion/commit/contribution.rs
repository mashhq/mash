//! A committed source's stored messages and lineage, written by difference.
//!
//! The result equals deleting the contribution and inserting the staged
//! source whole: rows whose chain values match stay, the rest are replaced.
use crate::{AppError, history::database, shared::server::Identity};
use mash_silver::ingestion::{Source, chain::Chain};
use sqlx::PgConnection;

/// The committed prefix a delta continues.
pub(super) struct Base {
    pub(super) messages: i64,
    pub(super) chain: String,
}

/// Whether the service still holds the prefix a delta continues: the same
/// chat, read with the same interpretation, with this chain value after its
/// `messages`th message. Only then are the staged messages its continuation.
pub(super) async fn holds(
    connection: &mut PgConnection,
    identity: &Identity,
    source: &Source,
    chat: &str,
    interpretation_version: u32,
    base: &Base,
) -> Result<bool, AppError> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.source_contributions c JOIN mash.source_messages m USING(group_id,node_id,provider,source_key) WHERE c.group_id=$1 AND c.node_id=$2 AND c.provider=$3 AND c.source_key=$4 AND c.chat_id=$5 AND c.interpretation_version=$6 AND m.ordinal=$7-1 AND m.chain=$8)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
        .bind(chat).bind(i64::from(interpretation_version)).bind(base.messages).bind(&base.chain)
        .fetch_one(connection).await.map_err(database)
}

/// Replace the source's messages from position `base` on with the attempt's
/// staged messages, keeping every stored row the new chain still matches.
/// Returns the rows written, for tests and measurement.
pub(super) async fn messages(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    source: &Source,
    base: Option<&Base>,
) -> Result<u64, AppError> {
    let staged: Vec<(i64, Option<String>)> = sqlx::query_as("SELECT ordinal,digest FROM mash.ingestion_messages WHERE group_id=$1 AND node_id=$2 AND attempt_id=$3 ORDER BY ordinal")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt)
        .fetch_all(&mut *connection).await.map_err(database)?;
    let offset = base.map_or(0, |base| base.messages);
    let mut chain = base.map_or_else(|| Ok(Chain::start()), |base| Chain::parse(&base.chain))?;
    let mut chains = Vec::with_capacity(staged.len());
    for (index, (ordinal, digest)) in staged.iter().enumerate() {
        if usize::try_from(*ordinal).ok() != Some(index) {
            return Err(AppError::database_data("staged source messages have a gap"));
        }
        let digest = digest.as_deref().ok_or_else(|| {
            AppError::usage("source attempt predates this service; send it again")
        })?;
        chain = chain.next(digest)?;
        chains.push(chain.hex());
    }
    let stored: Vec<(i64, Option<String>)> = sqlx::query_as("SELECT ordinal,chain FROM mash.source_messages WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4 AND ordinal>=$5 ORDER BY ordinal")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key).bind(offset)
        .fetch_all(&mut *connection).await.map_err(database)?;
    // The staged messages are positions offset.. of the new source. Keep the
    // stored rows up to the first position where the chains part.
    let mut first = offset;
    for ((ordinal, stored), chain) in stored.iter().zip(&chains) {
        if *ordinal != first || stored.as_deref() != Some(chain.as_str()) {
            break;
        }
        first += 1;
    }
    let kept =
        usize::try_from(first - offset).map_err(|_| AppError::internal("source too long"))?;
    sqlx::query("DELETE FROM mash.source_messages WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4 AND ordinal>=$5")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key).bind(first)
        .execute(&mut *connection).await.map_err(database)?;
    let ordinals: Vec<i64> = (kept..chains.len())
        .map(|index| i64::try_from(index).map_err(|_| AppError::internal("source too long")))
        .collect::<Result<_, _>>()?;
    let written = sqlx::query("INSERT INTO mash.source_messages(group_id,node_id,provider,source_key,ordinal,message_id,message,attachment_digests,chain) SELECT i.group_id,i.node_id,$4,$5,i.ordinal+$6,i.message_id,i.message,i.attachment_digests,c.chain FROM mash.ingestion_messages i JOIN unnest($7::bigint[],$8::text[]) c(ordinal,chain) ON c.ordinal=i.ordinal WHERE i.group_id=$1 AND i.node_id=$2 AND i.attempt_id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).bind(source.provider.as_str()).bind(&source.key)
        .bind(offset).bind(ordinals).bind(&chains[kept..])
        .execute(&mut *connection).await.map_err(database)?;
    Ok(written.rows_affected())
}

/// The source's lineage becomes the attempt's. A whole one replaces what is
/// stored by difference; one sent against a base (`expected` set) only adds
/// and changes entries, and the source's whole lineage must then have the
/// digest the client computed, or the commit is rejected and the client
/// sends it whole.
pub(super) async fn lineage(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    source: &Source,
    expected: Option<&str>,
) -> Result<(), AppError> {
    if expected.is_none() {
        sqlx::query("DELETE FROM mash.source_lineage l WHERE l.group_id=$1 AND l.node_id=$2 AND l.provider=$4 AND l.source_key=$5 AND NOT EXISTS(SELECT 1 FROM mash.ingestion_lineage i WHERE i.group_id=l.group_id AND i.node_id=l.node_id AND i.attempt_id=$3 AND i.message_id=l.message_id AND i.parent_id IS NOT DISTINCT FROM l.parent_id)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).bind(source.provider.as_str()).bind(&source.key)
            .execute(&mut *connection).await.map_err(database)?;
    }
    sqlx::query("INSERT INTO mash.source_lineage(group_id,node_id,provider,source_key,message_id,parent_id) SELECT i.group_id,i.node_id,$4,$5,i.message_id,i.parent_id FROM mash.ingestion_lineage i WHERE i.group_id=$1 AND i.node_id=$2 AND i.attempt_id=$3 AND NOT EXISTS(SELECT 1 FROM mash.source_lineage l WHERE l.group_id=i.group_id AND l.node_id=i.node_id AND l.provider=$4 AND l.source_key=$5 AND l.message_id=i.message_id AND l.parent_id IS NOT DISTINCT FROM i.parent_id) ON CONFLICT(group_id,node_id,provider,source_key,message_id) DO UPDATE SET parent_id=EXCLUDED.parent_id")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).bind(source.provider.as_str()).bind(&source.key)
        .execute(&mut *connection).await.map_err(database)?;
    let Some(expected) = expected else {
        return Ok(());
    };
    let stored: Vec<(String, Option<String>)> = sqlx::query_as("SELECT message_id,parent_id FROM mash.source_lineage WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
        .fetch_all(&mut *connection).await.map_err(database)?;
    let stored: mash_silver::claude::Lineage = stored.into_iter().collect();
    if mash_silver::ingestion::chain::lineage(&stored) != expected {
        return Err(AppError::usage(super::STALE_BASE));
    }
    Ok(())
}

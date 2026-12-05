use crate::{AppError, history::database, shared::server::Identity};
use mash_silver::ingestion::{Chat, Source, Stamp};
use sqlx::{FromRow, PgConnection, types::Json};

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
}

pub(super) async fn source(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
    count: u64,
) -> Result<(), AppError> {
    let staged = sqlx::query_as::<_, Attempt>("SELECT scan_id,provider,source_key,stamp,metadata,messages FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND id=$3")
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
    let previous: Option<Option<String>> = sqlx::query_scalar("SELECT chat_id FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&staged.provider).bind(&source.key)
        .fetch_optional(&mut *connection).await.map_err(database)?;
    sqlx::query("DELETE FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&staged.provider).bind(&source.key)
        .execute(&mut *connection).await.map_err(database)?;
    sqlx::query("INSERT INTO mash.source_contributions(group_id,node_id,provider,source_key,chat_id,metadata,stamp,modified_ns,interpretation_version) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&staged.provider).bind(&source.key).bind(&metadata.id)
        .bind(crate::history::value::JsonText(&metadata.0)).bind(&staged.stamp).bind(staged.stamp.modified_ns).bind(i64::from(staged.stamp.interpretation_version))
        .execute(&mut *connection).await.map_err(database)?;
    sqlx::query("INSERT INTO mash.source_messages(group_id,node_id,provider,source_key,ordinal,message_id,message,attachment_digests) SELECT group_id,node_id,$4,$5,ordinal,message_id,message,attachment_digests FROM mash.ingestion_messages WHERE group_id=$1 AND node_id=$2 AND attempt_id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).bind(&staged.provider).bind(&source.key)
        .execute(&mut *connection).await.map_err(database)?;
    sqlx::query("INSERT INTO mash.source_lineage(group_id,node_id,provider,source_key,message_id,parent_id) SELECT group_id,node_id,$4,$5,message_id,parent_id FROM mash.ingestion_lineage WHERE group_id=$1 AND node_id=$2 AND attempt_id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).bind(&staged.provider).bind(&source.key)
        .execute(&mut *connection).await.map_err(database)?;
    sqlx::query("INSERT INTO mash.attachments(group_id,node_id,digest,content) SELECT group_id,node_id,digest,content FROM mash.ingestion_attachments WHERE group_id=$1 AND node_id=$2 AND attempt_id=$3 ON CONFLICT DO NOTHING")
        .bind(&identity.group_id).bind(&identity.node_id).bind(attempt).execute(&mut *connection).await.map_err(database)?;
    reconcile::chat(connection, identity, &metadata.id).await?;
    if let Some(previous) = previous.flatten().filter(|id| id != &metadata.id) {
        reconcile::chat(connection, identity, &previous).await?;
    }
    super::scans::seen(connection, identity, &staged.scan_id, &source.key, false).await?;
    super::sources::abort(connection, identity, attempt).await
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

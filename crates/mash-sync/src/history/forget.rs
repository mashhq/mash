use super::{HistoryStore, database};
use crate::{
    AppError,
    shared::{protocol::ForgetResult, server::Identity},
};
use sqlx::PgConnection;

impl HistoryStore {
    /// Delete one chat and every memory that cited it, including old revisions.
    pub async fn forget(&self, identity: &Identity, id: &str) -> Result<ForgetResult, AppError> {
        crate::records::bounded(id, 512, "chat ID")?;
        let mut transaction = self.write(identity).await?;
        let result = forget(&mut transaction, identity, id).await?;
        transaction.commit().await.map_err(database)?;
        Ok(result)
    }
}

pub(super) async fn forget(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
) -> Result<ForgetResult, AppError> {
    let revision: i64 =
        sqlx::query_scalar("SELECT revision FROM mash.machines WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(database)?;
    let provider: Option<String> = sqlx::query_scalar("SELECT provider FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3 UNION SELECT provider FROM mash.tombstones WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 UNION SELECT provider FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 LIMIT 1")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).fetch_optional(&mut *connection).await.map_err(database)?;
    let Some(provider) = provider else {
        return Ok(ForgetResult {
            id: id.into(),
            forgotten: false,
            revision,
        });
    };
    let changed = sqlx::query("INSERT INTO mash.tombstones(group_id,node_id,provider,chat_id,forgotten_at) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING")
        .bind(&identity.group_id).bind(&identity.node_id).bind(provider).bind(id).bind(super::records::now()?)
        .execute(&mut *connection).await.map_err(database)?.rows_affected()>0;
    let records: Vec<String> = sqlx::query_scalar("SELECT DISTINCT record_id FROM mash.record_evidence WHERE group_id=$1 AND node_id=$2 AND chat_id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).fetch_all(&mut *connection).await.map_err(database)?;
    for record in &records {
        super::records::mutation::purge(connection, identity, record).await?;
    }
    forget_reviews(connection, identity, id).await?;
    sqlx::query(
        "DELETE FROM mash.record_checkpoints WHERE group_id=$1 AND node_id=$2 AND chat_id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(id)
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    super::usage::forget_chat(connection, identity, id).await?;
    forget_contributions(connection, identity, id).await?;
    sqlx::query("DELETE FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id=$3")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(id)
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    discard_attempts(connection, identity, id).await?;
    collect_attachments(connection, identity).await?;
    let revision = revision
        .checked_add(i64::from(changed))
        .ok_or_else(|| AppError::usage("history revision exhausted"))?;
    if changed || !records.is_empty() {
        super::records::mutation::bump(connection, identity).await?;
        super::ingestion::head::commit(connection, identity, revision, true).await?;
    }
    Ok(ForgetResult {
        id: id.into(),
        forgotten: true,
        revision,
    })
}

/// A review that cited the forgotten chat goes with it, whichever machine
/// owns the record it decided: the record reads as it did before the review.
async fn forget_reviews(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    let owners: Vec<String> = sqlx::query_scalar("WITH gone AS (DELETE FROM mash.record_reviews WHERE group_id=$1 AND reviewer_node=$2 AND evidence_chat=$3 RETURNING node_id) SELECT DISTINCT node_id FROM gone ORDER BY node_id")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat)
        .fetch_all(&mut *connection).await.map_err(database)?;
    for node_id in owners {
        let owner = Identity {
            node_id,
            ..identity.clone()
        };
        super::records::mutation::bump(connection, &owner).await?;
    }
    Ok(())
}

async fn forget_contributions(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    // Deletion cascades erase content and ancestry before retaining only the
    // acknowledged source stamp. An unchanged scan can still observe that stamp.
    let sources: Vec<(String, String, sqlx::types::Json<mash_silver::ingestion::Stamp>)> = sqlx::query_as(
        "DELETE FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 RETURNING provider,source_key,stamp",
    ).bind(&identity.group_id).bind(&identity.node_id).bind(chat)
        .fetch_all(&mut *connection).await.map_err(database)?;
    for (provider, source, stamp) in sources {
        sqlx::query("INSERT INTO mash.source_contributions(group_id,node_id,provider,source_key,stamp,modified_ns,interpretation_version) VALUES($1,$2,$3,$4,$5,$6,$7)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(provider).bind(source)
            .bind(&stamp).bind(stamp.modified_ns).bind(i64::from(stamp.interpretation_version))
            .execute(&mut *connection).await.map_err(database)?;
    }
    Ok(())
}

async fn discard_attempts(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    sqlx::query("UPDATE mash.ingestion_attempts SET metadata=NULL,bytes=0 WHERE group_id=$1 AND node_id=$2 AND chat_id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat).execute(&mut *connection).await.map_err(database)?;
    for statement in [
        "DELETE FROM mash.ingestion_messages m USING mash.ingestion_attempts a WHERE a.group_id=$1 AND a.node_id=$2 AND a.chat_id=$3 AND m.group_id=a.group_id AND m.node_id=a.node_id AND m.attempt_id=a.id",
        "DELETE FROM mash.ingestion_lineage m USING mash.ingestion_attempts a WHERE a.group_id=$1 AND a.node_id=$2 AND a.chat_id=$3 AND m.group_id=a.group_id AND m.node_id=a.node_id AND m.attempt_id=a.id",
        "DELETE FROM mash.ingestion_attachments m USING mash.ingestion_attempts a WHERE a.group_id=$1 AND a.node_id=$2 AND a.chat_id=$3 AND m.group_id=a.group_id AND m.node_id=a.node_id AND m.attempt_id=a.id",
    ] {
        sqlx::query(statement)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(chat)
            .execute(&mut *connection)
            .await
            .map_err(database)?;
    }
    Ok(())
}

async fn collect_attachments(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<(), AppError> {
    sqlx::query("DELETE FROM mash.attachments a WHERE a.group_id=$1 AND a.node_id=$2 AND NOT EXISTS(SELECT 1 FROM mash.message_details m CROSS JOIN LATERAL jsonb_array_elements(m.display_attachments) item WHERE m.group_id=a.group_id AND m.node_id=a.node_id AND item->>'digest'=a.digest) AND NOT EXISTS(SELECT 1 FROM mash.source_messages m WHERE m.group_id=a.group_id AND m.node_id=a.node_id AND a.digest=ANY(m.attachment_digests)) AND NOT EXISTS(SELECT 1 FROM mash.ingestion_messages m WHERE m.group_id=a.group_id AND m.node_id=a.node_id AND a.digest=ANY(m.attachment_digests))")
        .bind(&identity.group_id).bind(&identity.node_id).execute(connection).await.map_err(database)?;
    Ok(())
}

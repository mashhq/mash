use super::{HistoryStore, database};
use crate::{
    AppError,
    shared::{protocol::ForgetResult, server::Identity},
};
use sqlx::PgConnection;

/// How often a forget starts again because a review citing its chat, or
/// naming a record it removes, was written for another machine while it took
/// its locks.
pub(super) const LOCK_ROUNDS: usize = 4;

impl HistoryStore {
    /// Positions in a bounded incoming batch whose chat was forgotten anywhere
    /// in this group. Return positions rather than copying potentially large
    /// untrusted IDs back through the database result buffers.
    pub async fn forgotten_chat_positions(
        &self,
        identity: &Identity,
        chats: &[&str],
    ) -> Result<Vec<usize>, AppError> {
        if chats.len() > 12_000 {
            return Err(AppError::usage("too many incoming scored chat IDs"));
        }
        if chats.is_empty() {
            return Ok(Vec::new());
        }
        let positions: Vec<i64> = sqlx::query_scalar(
            "SELECT candidate.position FROM unnest($2::text[]) WITH ORDINALITY AS candidate(chat_id,position)
             WHERE EXISTS(SELECT 1 FROM mash.tombstones t WHERE t.group_id=$1 AND t.chat_id=candidate.chat_id)
             ORDER BY candidate.position LIMIT 12000",
        )
        .bind(&identity.group_id)
        .bind(chats)
        .fetch_all(&self.pool)
        .await
        .map_err(database)?;
        positions
            .into_iter()
            .map(|position| {
                position
                    .checked_sub(1)
                    .and_then(|position| usize::try_from(position).ok())
                    .filter(|position| *position < chats.len())
                    .ok_or_else(|| AppError::database_data("invalid forgotten chat position"))
            })
            .collect()
    }

    /// Delete one chat and every memory that cited it, including old revisions.
    pub async fn forget(&self, identity: &Identity, id: &str) -> Result<ForgetResult, AppError> {
        crate::records::bounded(id, 512, "chat ID")?;
        for _ in 0..LOCK_ROUNDS {
            // The machine lock first, as ingestion takes it: the chat's
            // deletion and tombstone exclude a commit of its source.
            let mut transaction = self.write(identity).await?;
            let locked = lock_records(&mut transaction, identity, id).await?;
            // Deleting the chat cascades through every message and derived
            // row, so once the locks are held it runs under the bulk limit.
            super::bulk_limits(&mut transaction).await?;
            if let Some(result) = forget(&mut transaction, identity, id, &locked).await? {
                transaction.commit().await.map_err(database)?;
                // Statement statistics can name what was forgotten.
                self.reset_statements().await?;
                return Ok(result);
            }
            transaction.rollback().await.map_err(database)?;
        }
        Err(crate::records::conflict(
            "reviews citing this chat kept changing while it was forgotten; forget it again",
        ))
    }
}

/// Lock the records of every machine whose record revision this forget
/// moves, in machine order (`locks::lock_records`): the forgetting machine,
/// each machine owning a record that a review made here decided by citing
/// the chat, and each machine holding a review that names a record citing
/// it. Two forgets that each hold the other's review evidence, or a forget
/// and a review of a pair it removes, therefore wait for one another instead
/// of deadlocking. The machines are read before those locks are held, so a
/// review written in between is found by `forget_reviews` or `purge`, which
/// start over.
async fn lock_records(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<Vec<String>, AppError> {
    let mut machines: Vec<String> = sqlx::query_scalar("SELECT DISTINCT node_id FROM mash.record_reviews WHERE group_id=$1 AND reviewer_node=$2 AND evidence_chat=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat)
        .fetch_all(&mut *connection).await.map_err(database)?;
    let records: Vec<String> = sqlx::query_scalar("SELECT DISTINCT record_id FROM mash.record_evidence WHERE group_id=$1 AND node_id=$2 AND chat_id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat)
        .fetch_all(&mut *connection).await.map_err(database)?;
    machines.extend(super::records::mutation::naming(connection, identity, &records).await?);
    super::locks::lock_records(connection, identity, machines).await
}

/// Forget the chat under the locks of `locked`; `None` when a review of a
/// record on a machine outside them cites it, and nothing may be committed.
pub(super) async fn forget(
    connection: &mut PgConnection,
    identity: &Identity,
    id: &str,
    locked: &[String],
) -> Result<Option<ForgetResult>, AppError> {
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
        return Ok(Some(ForgetResult {
            id: id.into(),
            forgotten: false,
            revision,
        }));
    };
    let changed = sqlx::query("INSERT INTO mash.tombstones(group_id,node_id,provider,chat_id,forgotten_at) VALUES($1,$2,$3,$4,$5) ON CONFLICT DO NOTHING")
        .bind(&identity.group_id).bind(&identity.node_id).bind(provider).bind(id).bind(super::records::now()?)
        .execute(&mut *connection).await.map_err(database)?.rows_affected()>0;
    let records: Vec<String> = sqlx::query_scalar("SELECT DISTINCT record_id FROM mash.record_evidence WHERE group_id=$1 AND node_id=$2 AND chat_id=$3")
        .bind(&identity.group_id).bind(&identity.node_id).bind(id).fetch_all(&mut *connection).await.map_err(database)?;
    for record in &records {
        if !super::records::mutation::purge(connection, identity, record, locked).await? {
            return Ok(None);
        }
    }
    if !forget_reviews(connection, identity, id, locked).await? {
        return Ok(None);
    }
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
    // After the chat's row: a keep of what is derived from the chat locks
    // that row (`annotations::lock_chat`), so one that waited for this
    // forget finds the chat gone, and none written before it survives.
    super::chapter_names::forget_chapter_names(connection, identity, id).await?;
    super::annotations::forget_annotations(connection, identity, id).await?;
    discard_attempts(connection, identity, id).await?;
    collect_attachments(connection, identity).await?;
    // A rename only this chat showed goes with it.
    super::projects::prune(connection, &identity.group_id).await?;
    let revision = revision
        .checked_add(i64::from(changed))
        .ok_or_else(|| AppError::usage("history revision exhausted"))?;
    if changed || !records.is_empty() {
        super::records::mutation::bump(connection, identity).await?;
        super::ingestion::head::commit(connection, identity, revision, true).await?;
    }
    Ok(Some(ForgetResult {
        id: id.into(),
        forgotten: true,
        revision,
    }))
}

/// A review that cited the forgotten chat goes with it, whichever machine
/// owns the record it decided: the record reads as it did before the review.
/// Each owner's record revision moves under its lock, taken in `locked`;
/// false when an owner is not among them, and the forget must start over.
async fn forget_reviews(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
    locked: &[String],
) -> Result<bool, AppError> {
    let owners: Vec<String> = sqlx::query_scalar("WITH gone AS (DELETE FROM mash.record_reviews WHERE group_id=$1 AND reviewer_node=$2 AND evidence_chat=$3 RETURNING node_id) SELECT DISTINCT node_id FROM gone ORDER BY node_id")
        .bind(&identity.group_id).bind(&identity.node_id).bind(chat)
        .fetch_all(&mut *connection).await.map_err(database)?;
    if owners.iter().any(|owner| !locked.contains(owner)) {
        return Ok(false);
    }
    for node_id in owners {
        let owner = Identity {
            node_id,
            ..identity.clone()
        };
        super::records::mutation::bump(connection, &owner).await?;
    }
    Ok(true)
}

async fn forget_contributions(
    connection: &mut PgConnection,
    identity: &Identity,
    chat: &str,
) -> Result<(), AppError> {
    // Deletion cascades erase content and ancestry before retaining only the
    // acknowledged source stamp. An unchanged scan can still observe that stamp.
    let sources: Vec<(String, String, sqlx::types::Json<mash_ingest::ingestion::Stamp>)> = sqlx::query_as(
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

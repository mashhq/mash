//! Every accepted upload and its acknowledgement share one PostgreSQL commit.
use super::{HistoryStore, database};
use crate::{AppError, shared::server::Identity};
use mash_ingest::ingestion::{Receipt, Upload};
use sqlx::{PgConnection, types::Json};
use tracing::Instrument as _;

const MAX_TRANSACTION_ATTEMPTS: u8 = 8;

#[cfg(test)]
mod batch_tests;
mod commands;
mod commit;
#[cfg(test)]
mod concurrency_tests;
#[cfg(test)]
mod coverage_tests;
#[cfg(test)]
mod delta_tests;
pub(super) mod head;
#[cfg(test)]
mod limit_tests;
#[cfg(test)]
mod nul_tests;
#[cfg(test)]
mod privacy_tests;
#[cfg(test)]
mod provenance_tests;
#[cfg(test)]
mod reconciliation_tests;
mod rejection;
mod scans;
#[cfg(test)]
mod scoped_tests;
#[cfg(test)]
mod search_tests;
mod sources;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReceiptOrigin {
    Accepted,
    Replayed,
}

impl HistoryStore {
    pub async fn ingest(&self, identity: &Identity, upload: &Upload) -> Result<Receipt, AppError> {
        self.ingest_group(identity, std::slice::from_ref(upload))
            .await?
            .pop()
            .map(|(receipt, _)| receipt)
            .ok_or_else(|| AppError::internal("missing ingestion receipt"))
    }

    #[tracing::instrument(name = "history_ingest", skip_all)]
    pub(crate) async fn ingest_group(
        &self,
        identity: &Identity,
        uploads: &[Upload],
    ) -> Result<Vec<(Receipt, ReceiptOrigin)>, AppError> {
        for upload in uploads {
            upload.validate()?;
        }
        let mut attempts = 0;
        loop {
            let mut transaction = self
                .write_bulk(identity)
                .instrument(tracing::info_span!(
                    "history_ingest_begin",
                    attempt = attempts + 1
                ))
                .await
                .map_err(|error| phase(error, "admission", attempts + 1))?;
            attempts += 1;
            let accepted = async {
                if attempts > 1 {
                    serialize_chat_writers(&mut transaction).await?;
                }
                let mut receipts = Vec::with_capacity(uploads.len());
                for upload in uploads {
                    receipts.push(accept(&mut transaction, identity, upload).await?);
                }
                Ok::<_, AppError>(receipts)
            };
            let accepted = match accepted
                .instrument(tracing::info_span!(
                    "history_ingest_apply",
                    attempt = attempts
                ))
                .await
            {
                Ok(receipt) => receipt,
                Err(error) => {
                    // A deadlock may abort CommitSource's inner savepoint.
                    // Finish the entire native transaction before replaying
                    // the immutable command and its receipt checks.
                    transaction
                        .rollback()
                        .instrument(tracing::info_span!(
                            "history_ingest_rollback",
                            attempt = attempts
                        ))
                        .await
                        .map_err(database)
                        .map_err(|error| phase(error, "rollback", attempts))?;
                    if error.transaction_abort() == Some(mash_model::TransactionAbort::Deadlock)
                        && attempts < MAX_TRANSACTION_ATTEMPTS
                    {
                        // Immediate re-entry can repeatedly lose the same
                        // lock cycle. Back off with equal jitter
                        // and no transaction held. Entropy failure uses the cap.
                        // The replay then takes its turn among chat writers,
                        // so it cannot join another cycle.
                        let ceiling_ms = (100_u64 << (attempts - 1)).min(2_000);
                        let delay_ms = getrandom::u64().map_or(ceiling_ms, |random| {
                            ceiling_ms / 2 + random % (ceiling_ms / 2 + 1)
                        });
                        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
                        continue;
                    }
                    return Err(phase(error, "command acceptance", attempts));
                }
            };
            // Commit and transport errors have no automatic retry path.
            transaction
                .commit()
                .instrument(tracing::info_span!(
                    "history_ingest_commit",
                    attempt = attempts
                ))
                .await
                .map_err(database)
                .map_err(|error| phase(error, "commit", attempts))?;
            return Ok(accepted);
        }
    }
}

/// Make a transaction replayed after a deadlock the only chat writer until
/// it ends. Chat writers that each hold a chat write and wait for one
/// another form a cycle, and PostgreSQL ends one of them. This lock
/// conflicts with every other transaction's chat writes and is taken before
/// the replay writes anything, so the replay waits for writers in flight and
/// then runs alone. Readers are not blocked, and a transaction that never
/// deadlocks never takes it.
async fn serialize_chat_writers(connection: &mut PgConnection) -> Result<(), AppError> {
    sqlx::query("LOCK TABLE mash.chats IN SHARE ROW EXCLUSIVE MODE")
        .execute(connection)
        .await
        .map_err(database)?;
    Ok(())
}

fn phase(mut error: AppError, phase: &str, attempt: u8) -> AppError {
    if error.transaction_abort() == Some(mash_model::TransactionAbort::Deadlock) {
        error.error.message = format!(
            "{} during ingestion {phase} (transaction attempt {attempt})",
            error.error.message
        );
    }
    error
}

async fn accept(
    connection: &mut PgConnection,
    identity: &Identity,
    upload: &Upload,
) -> Result<(Receipt, ReceiptOrigin), AppError> {
    let (instance, sequence, revision): (Option<String>, i64, i64) = sqlx::query_as(
        "SELECT ingestion_instance,ingestion_sequence,revision FROM mash.machines WHERE group_id=$1 AND node_id=$2",
    ).bind(&identity.group_id).bind(&identity.node_id).fetch_one(&mut *connection).await.map_err(database)?;
    if instance
        .as_ref()
        .is_some_and(|instance| instance != &upload.instance)
    {
        return Err(AppError::usage(
            "ingestion installation is no longer admitted",
        ));
    }
    let next = i64::try_from(upload.sequence)
        .map_err(|_| AppError::usage("ingestion sequence exhausted"))?;
    let operation = format!("{}:{}", upload.instance, upload.sequence);
    if next <= sequence {
        let receipt: Option<Json<Receipt>> = sqlx::query_scalar(
            "SELECT result FROM mash.ingestion_receipts WHERE group_id=$1 AND node_id=$2 AND operation_id=$3 AND request_digest=$4",
        ).bind(&identity.group_id).bind(&identity.node_id).bind(&operation).bind(&upload.digest)
            .fetch_optional(&mut *connection).await.map_err(database)?;
        return receipt
            .map(|receipt| (receipt.0, ReceiptOrigin::Replayed))
            .ok_or_else(|| AppError::usage("ingestion retry differs from the accepted command"));
    }
    if sequence.checked_add(1) != Some(next) {
        return Err(AppError::usage("ingestion command is out of sequence"));
    }
    let (changed, outcome) = rejection::apply(connection, identity, &upload.command).await?;
    let revision = revision
        .checked_add(i64::from(changed))
        .ok_or_else(|| AppError::usage("history revision exhausted"))?;
    let receipt = Receipt {
        instance: upload.instance.clone(),
        sequence: upload.sequence,
        digest: upload.digest.clone(),
        history_revision: u64::try_from(revision)
            .map_err(|_| AppError::database_data("negative history revision"))?,
        outcome,
    };
    if matches!(
        receipt.outcome,
        mash_ingest::ingestion::Outcome::Rejected { .. }
    ) {
        head::commit(connection, identity, revision, false).await?;
    } else {
        head::update(connection, identity, upload, revision, changed).await?;
    }
    sqlx::query("UPDATE mash.machines SET ingestion_instance=$3,ingestion_sequence=$4,revision=$5 WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).bind(&upload.instance).bind(next).bind(revision)
        .execute(&mut *connection).await.map_err(database)?;
    sqlx::query("INSERT INTO mash.ingestion_receipts(group_id,node_id,operation_id,request_digest,revision,result) VALUES($1,$2,$3,$4,$5,$6)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(operation).bind(&upload.digest).bind(revision).bind(Json(&receipt))
        .execute(connection).await.map_err(database)?;
    Ok((receipt, ReceiptOrigin::Accepted))
}

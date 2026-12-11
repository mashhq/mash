use super::{commit, scans, sources};
use crate::{AppError, shared::server::Identity};
use mash_silver::ingestion::Command;
use sqlx::PgConnection;

pub(super) async fn apply(
    connection: &mut PgConnection,
    identity: &Identity,
    command: &Command,
) -> Result<bool, AppError> {
    match command {
        Command::StartScan {
            scan,
            provider,
            interpretation_version,
            authoritative,
            cutoff_modified_ns,
        } => {
            scans::start(
                connection,
                identity,
                scan,
                *provider,
                *interpretation_version,
                *authoritative,
                *cutoff_modified_ns,
            )
            .await?;
        }
        Command::BeginSource {
            scan,
            attempt,
            source,
            stamp,
            chat,
        } => {
            sources::begin(connection, identity, scan, attempt, source, stamp, chat).await?;
        }
        Command::AppendMessages {
            attempt,
            offset,
            messages,
        } => {
            sources::messages(connection, identity, attempt, *offset, messages).await?;
        }
        Command::AppendAttachment {
            attempt,
            metadata,
            data,
        } => {
            sources::attachment(connection, identity, attempt, metadata, data).await?;
        }
        Command::AppendLineage { attempt, parents } => {
            sources::lineage(connection, identity, attempt, parents).await?;
        }
        Command::AbortSource { attempt } => sources::abort(connection, identity, attempt).await?,
        Command::CommitSource { attempt, messages } => {
            commit::source(connection, identity, attempt, *messages).await?;
            return Ok(true);
        }
        Command::ObserveSource {
            scan,
            source,
            stamp,
        } => scans::observe(connection, identity, scan, source, stamp, false).await?,
        Command::ObserveSources { scan, sources } => {
            // One transaction: either every source in the batch is seen or,
            // when one no longer matches its contribution, none is.
            for observed in sources {
                scans::observe(
                    connection,
                    identity,
                    scan,
                    &observed.source,
                    &observed.stamp,
                    false,
                )
                .await?;
            }
        }
        Command::RejectSource {
            scan,
            source,
            stamp,
        } => scans::observe(connection, identity, scan, source, stamp, true).await?,
        Command::RemoveSource {
            scan,
            source,
            stamp,
        } => {
            scans::verify(connection, identity, scan, source, stamp).await?;
            scans::seen(connection, identity, scan, &source.key, false).await?;
            return commit::remove(connection, identity, source, Some(stamp)).await;
        }
        Command::FinishScan { scan, complete } => {
            return scans::finish(connection, identity, scan, *complete).await;
        }
    }
    Ok(false)
}

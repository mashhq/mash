//! Rejected source commits retain old history and a replayable receipt.
use super::{commands, commit, scans, sources};
use crate::{AppError, ErrorKind, history::database, shared::server::Identity};
use mash_ingest::ingestion::{Command, Outcome, Source};
use sqlx::{Acquire, PgConnection};

pub(super) async fn apply(
    connection: &mut PgConnection,
    identity: &Identity,
    command: &Command,
) -> Result<(bool, Outcome), AppError> {
    let Command::CommitSource { attempt, .. } = command else {
        return commands::apply(connection, identity, command)
            .await
            .map(|changed| (changed, Outcome::Applied));
    };
    let mut savepoint = connection.begin().await.map_err(database)?;
    match commands::apply(&mut savepoint, identity, command).await {
        Ok(changed) => {
            savepoint.commit().await.map_err(database)?;
            Ok((changed, Outcome::Applied))
        }
        Err(error)
            if matches!(
                error.error.kind,
                ErrorKind::Usage | ErrorKind::Configuration
            ) =>
        {
            savepoint.rollback().await.map_err(database)?;
            reject(connection, identity, attempt).await?;
            Ok((
                false,
                Outcome::Rejected {
                    message: error.error.message,
                },
            ))
        }
        Err(error) => Err(error),
    }
}

async fn reject(
    connection: &mut PgConnection,
    identity: &Identity,
    attempt: &str,
) -> Result<(), AppError> {
    let staged = sqlx::query_as::<_, commit::Attempt>(
        "SELECT scan_id,provider,source_key,stamp,metadata,messages,base_messages,base_chain,base_lineage FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND id=$3",
    ).bind(&identity.group_id).bind(&identity.node_id).bind(attempt)
        .fetch_optional(&mut *connection).await.map_err(database)?
        .ok_or_else(|| AppError::usage("source attempt does not exist"))?;
    let source = Source {
        provider: staged
            .provider
            .parse()
            .map_err(|_| AppError::database_data("invalid source provider"))?,
        key: staged.source_key,
    };
    scans::observe(
        connection,
        identity,
        &staged.scan_id,
        &source,
        &staged.stamp,
        true,
    )
    .await?;
    sources::abort(connection, identity, attempt).await
}

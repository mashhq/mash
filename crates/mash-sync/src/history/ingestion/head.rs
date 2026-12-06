use crate::{AppError, history::Head, history::database, shared::server::Identity};
use mash_silver::{
    certificate::{Certificate, Completeness, INTERPRETATION_VERSION},
    ingestion::{Command, Upload},
};
use sqlx::{PgConnection, types::Json};

pub(super) async fn update(
    connection: &mut PgConnection,
    identity: &Identity,
    upload: &Upload,
    revision: i64,
    changed: bool,
) -> Result<(), AppError> {
    if !changed
        && !matches!(
            upload.command,
            Command::StartScan { .. } | Command::FinishScan { .. } | Command::RejectSource { .. }
        )
    {
        return Ok(());
    }
    commit(connection, identity, revision, changed).await
}

pub(in crate::history) async fn commit(
    connection: &mut PgConnection,
    identity: &Identity,
    revision: i64,
    changed: bool,
) -> Result<(), AppError> {
    let (instance, previous): (String, Option<Json<Head>>) =
        sqlx::query_as("SELECT instance,head FROM mash.machines WHERE group_id=$1 AND node_id=$2")
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_one(&mut *connection)
            .await
            .map_err(database)?;
    let previous = previous.map(|head| head.0);
    let fingerprint = fingerprint(connection, identity).await?;
    let state = mash_silver::revision::State::next(
        previous
            .as_ref()
            .and_then(|head| head.silver_revision.as_ref()),
        fingerprint,
    )?;
    let source = coverage(
        connection,
        identity,
        u64::try_from(revision)
            .map_err(|_| AppError::database_data("negative history revision"))?,
    )
    .await?;
    let now = crate::history::now();
    let head = Head {
        instance,
        revision,
        version: crate::history::token()?,
        silver_revision: Some(state),
        source_silver: Some(source),
        last_synced_at: Some(now.clone()),
        last_updated_at: if changed {
            Some(now)
        } else {
            previous.and_then(|head| head.last_updated_at)
        },
    };
    crate::history::writing::put_head(connection, identity, &head).await
}

async fn fingerprint(
    connection: &mut PgConnection,
    identity: &Identity,
) -> Result<String, AppError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id,fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2 ORDER BY id",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"mash-history-v1\0");
    for (id, fingerprint) in rows {
        for value in [id, fingerprint] {
            hasher.update(&(value.len() as u64).to_le_bytes());
            hasher.update(value.as_bytes());
        }
    }
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT provider,chat_id FROM mash.tombstones WHERE group_id=$1 AND node_id=$2 ORDER BY provider,chat_id")
        .bind(&identity.group_id).bind(&identity.node_id).fetch_all(connection).await.map_err(database)?;
    hasher.update(b"\0tombstones\0");
    for (provider, id) in rows {
        for value in [provider, id] {
            hasher.update(&(value.len() as u64).to_le_bytes());
            hasher.update(value.as_bytes());
        }
    }
    Ok(hasher.finalize().to_hex().to_string())
}

async fn coverage(
    connection: &mut PgConnection,
    identity: &Identity,
    revision: u64,
) -> Result<Certificate, AppError> {
    let (scans, pending, incomplete, rejected, outdated): (i64, i64, i64, i64, bool) = sqlx::query_as("WITH latest AS (SELECT DISTINCT ON(provider) complete,interpretation_version FROM mash.ingestion_scans WHERE group_id=$1 AND node_id=$2 ORDER BY provider,start_sequence DESC) SELECT count(*),count(*) FILTER(WHERE complete IS NULL),count(*) FILTER(WHERE complete=false OR interpretation_version<>$3),(SELECT count(*) FROM mash.source_rejections WHERE group_id=$1 AND node_id=$2),EXISTS(SELECT 1 FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND interpretation_version<>$3) FROM latest")
        .bind(&identity.group_id).bind(&identity.node_id).bind(i64::from(INTERPRETATION_VERSION))
        .fetch_one(connection).await.map_err(database)?;
    let completeness = if scans == 0 {
        Completeness::Unverified
    } else if pending > 0 {
        Completeness::Pending
    } else if outdated {
        Completeness::Unverified
    } else if incomplete > 0 || rejected > 0 {
        Completeness::Incomplete
    } else {
        Completeness::Complete
    };
    Ok(Certificate {
        revision,
        interpretation_version: INTERPRETATION_VERSION,
        completeness,
        rejected_sources: u64::try_from(rejected)
            .map_err(|_| AppError::database_data("negative source count"))?,
    })
}

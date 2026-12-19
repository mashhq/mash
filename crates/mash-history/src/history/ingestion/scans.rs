use crate::{AppError, history::database, shared::server::Identity};
use mash_ingest::ingestion::{Command, Observation, Source, Stamp};
use sqlx::{PgConnection, types::Json};

/// Start the scan a `StartScan` command names.
pub(super) async fn start(
    connection: &mut PgConnection,
    identity: &Identity,
    command: &Command,
) -> Result<(), AppError> {
    let Command::StartScan {
        scan,
        provider,
        interpretation_version,
        authoritative,
        cutoff_modified_ns,
        selection,
    } = command
    else {
        return Err(AppError::internal("not a scan's start"));
    };
    // A resumed queue acknowledges each old command first. A newly started scan
    // abandons only staging for this provider, retaining all committed sources.
    sqlx::query("UPDATE mash.ingestion_scans SET complete=false WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND complete IS NULL")
        .bind(&identity.group_id).bind(&identity.node_id).bind(provider.as_str()).execute(&mut *connection).await.map_err(database)?;
    sqlx::query(
        "DELETE FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND provider=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(provider.as_str())
    .execute(&mut *connection)
    .await
    .map_err(database)?;
    sqlx::query("INSERT INTO mash.ingestion_scans(group_id,node_id,id,provider,interpretation_version,authoritative,cutoff_modified_ns,start_sequence,selection) SELECT group_id,node_id,$3,$4,$5,$6,$7,ingestion_sequence+1,$8 FROM mash.machines WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id).bind(&identity.node_id).bind(scan).bind(provider.as_str())
        .bind(i64::from(*interpretation_version)).bind(authoritative).bind(cutoff_modified_ns)
        .bind(selection.as_str()).execute(connection).await.map_err(database)?;
    Ok(())
}

pub(super) async fn verify(
    connection: &mut PgConnection,
    identity: &Identity,
    scan: &str,
    source: &Source,
    stamp: &Stamp,
) -> Result<(), AppError> {
    let valid: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.ingestion_scans WHERE group_id=$1 AND node_id=$2 AND id=$3 AND provider=$4 AND interpretation_version=$5 AND complete IS NULL)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(scan).bind(source.provider.as_str()).bind(i64::from(stamp.interpretation_version))
        .fetch_one(connection).await.map_err(database)?;
    if !valid {
        return Err(AppError::usage("source does not belong to an active scan"));
    }
    Ok(())
}

pub(super) async fn seen(
    connection: &mut PgConnection,
    identity: &Identity,
    scan: &str,
    key: &str,
    rejected: bool,
) -> Result<(), AppError> {
    sqlx::query("INSERT INTO mash.scan_sources(group_id,node_id,scan_id,source_key,rejected) VALUES($1,$2,$3,$4,$5) ON CONFLICT(group_id,node_id,scan_id,source_key) DO UPDATE SET rejected=EXCLUDED.rejected")
        .bind(&identity.group_id).bind(&identity.node_id).bind(scan).bind(key).bind(rejected).execute(&mut *connection).await.map_err(database)?;
    if !rejected {
        sqlx::query("DELETE FROM mash.source_rejections r USING mash.ingestion_scans s WHERE r.group_id=$1 AND r.node_id=$2 AND r.source_key=$4 AND s.group_id=r.group_id AND s.node_id=r.node_id AND s.provider=r.provider AND s.id=$3")
            .bind(&identity.group_id).bind(&identity.node_id).bind(scan).bind(key)
            .execute(connection).await.map_err(database)?;
    }
    Ok(())
}

pub(super) async fn observe(
    connection: &mut PgConnection,
    identity: &Identity,
    scan: &str,
    source: &Source,
    stamp: &Stamp,
    rejected: bool,
) -> Result<(), AppError> {
    verify(connection, identity, scan, source, stamp).await?;
    if rejected {
        sqlx::query("INSERT INTO mash.source_rejections(group_id,node_id,provider,source_key,modified_ns) VALUES($1,$2,$3,$4,$5) ON CONFLICT(group_id,node_id,provider,source_key) DO UPDATE SET modified_ns=EXCLUDED.modified_ns")
            .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key).bind(stamp.modified_ns)
            .execute(&mut *connection).await.map_err(database)?;
    } else {
        let kept: Option<Json<Stamp>> = sqlx::query_scalar("SELECT stamp FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND source_key=$4")
            .bind(&identity.group_id).bind(&identity.node_id).bind(source.provider.as_str()).bind(&source.key)
            .fetch_optional(&mut *connection).await.map_err(database)?;
        if kept.as_ref().map(|value| &value.0) != Some(stamp) {
            return Err(AppError::usage(
                "unchanged source has no matching committed contribution",
            ));
        }
    }
    seen(connection, identity, scan, &source.key, rejected).await
}

pub(super) async fn observe_batch(
    connection: &mut PgConnection,
    identity: &Identity,
    scan: &str,
    sources: &[Observation],
) -> Result<(), AppError> {
    let first = sources
        .first()
        .ok_or_else(|| AppError::usage("invalid ingestion observation batch size"))?;
    verify(connection, identity, scan, &first.source, &first.stamp).await?;
    let provider = first.source.provider;
    if sources.iter().any(|entry| {
        entry.source.provider != provider
            || entry.stamp.interpretation_version != first.stamp.interpretation_version
    }) {
        return Err(AppError::usage("source does not belong to an active scan"));
    }

    // Upload validation bounds the batch and rejects duplicate keys. Check
    // every stamp against its scoped, committed contribution before writing.
    let keys: Vec<_> = sources
        .iter()
        .map(|entry| entry.source.key.as_str())
        .collect();
    let stamps: Vec<_> = sources.iter().map(|entry| Json(&entry.stamp)).collect();
    let matched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM unnest($4::text[], $5::jsonb[]) AS requested(source_key, stamp)
         JOIN mash.source_contributions AS kept USING (source_key, stamp)
         WHERE kept.group_id=$1 AND kept.node_id=$2 AND kept.provider=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(provider.as_str())
    .bind(&keys)
    .bind(&stamps)
    .fetch_one(&mut *connection)
    .await
    .map_err(database)?;
    if usize::try_from(matched).ok() != Some(sources.len()) {
        return Err(AppError::usage(
            "unchanged source has no matching committed contribution",
        ));
    }
    sqlx::query(
        "WITH observed AS (
             INSERT INTO mash.scan_sources(group_id,node_id,scan_id,source_key,rejected)
             SELECT $1,$2,$3,source_key,false FROM unnest($5::text[]) AS keys(source_key)
             ON CONFLICT(group_id,node_id,scan_id,source_key) DO UPDATE SET rejected=false
         )
         DELETE FROM mash.source_rejections
         WHERE group_id=$1 AND node_id=$2 AND provider=$4 AND source_key=ANY($5)",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(scan)
    .bind(provider.as_str())
    .bind(&keys)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

pub(super) async fn finish(
    connection: &mut PgConnection,
    identity: &Identity,
    scan: &str,
    complete: bool,
) -> Result<bool, AppError> {
    let state: Option<(String, bool, Option<i64>)> = sqlx::query_as("SELECT provider,authoritative,cutoff_modified_ns FROM mash.ingestion_scans WHERE group_id=$1 AND node_id=$2 AND id=$3 AND complete IS NULL")
        .bind(&identity.group_id).bind(&identity.node_id).bind(scan).fetch_optional(&mut *connection).await.map_err(database)?;
    let (provider, authoritative, cutoff) =
        state.ok_or_else(|| AppError::usage("scan is no longer active"))?;
    let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2 AND scan_id=$3)")
        .bind(&identity.group_id).bind(&identity.node_id).bind(scan).fetch_one(&mut *connection).await.map_err(database)?;
    if pending {
        return Err(AppError::usage("scan still has an unfinished source"));
    }
    let mut changed = false;
    if complete && authoritative {
        // A narrower scan provides no evidence about old rejected sources.
        sqlx::query("DELETE FROM mash.source_rejections r WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND ($5::bigint IS NULL OR modified_ns >= $5) AND NOT EXISTS(SELECT 1 FROM mash.scan_sources seen WHERE seen.group_id=r.group_id AND seen.node_id=r.node_id AND seen.scan_id=$4 AND seen.source_key=r.source_key)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&provider).bind(scan).bind(cutoff)
            .execute(&mut *connection).await.map_err(database)?;
        let missing: Vec<String> = sqlx::query_scalar("SELECT source_key FROM mash.source_contributions s WHERE group_id=$1 AND node_id=$2 AND provider=$3 AND ($5::bigint IS NULL OR modified_ns >= $5) AND NOT EXISTS(SELECT 1 FROM mash.scan_sources seen WHERE seen.group_id=s.group_id AND seen.node_id=s.node_id AND seen.scan_id=$4 AND seen.source_key=s.source_key)")
            .bind(&identity.group_id).bind(&identity.node_id).bind(&provider).bind(scan).bind(cutoff)
            .fetch_all(&mut *connection).await.map_err(database)?;
        let provider = provider
            .parse()
            .map_err(|_| AppError::database_data("invalid scan provider"))?;
        for key in missing {
            changed |= super::commit::remove(connection, identity, &Source { provider, key }, None)
                .await?;
        }
    }
    sqlx::query(
        "UPDATE mash.ingestion_scans SET complete=$4 WHERE group_id=$1 AND node_id=$2 AND id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(scan)
    .bind(complete)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(changed)
}

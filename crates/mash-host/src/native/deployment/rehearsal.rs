//! One fresh private dump, one disposable database, one migration attempt.
//! The durable receipt precedes each mutation; an ambiguous create is left
//! for inspection rather than retried or guessed to belong to this operation.
use super::{DatabaseOperation, maintenance::Database};
use crate::{AppError, platform::durable};
use mash_protocol::shared::server::deployment::DatabasePreflight;
use serde::Serialize;
use std::{ffi::OsString, path::Path, time::Duration};

const LONG: Duration = Duration::from_mins(30);
#[cfg(test)]
mod real;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Capturing,
    Creating,
    Restoring,
    Rehearsing,
    Cleaning,
    Cleaned,
}

#[derive(Serialize)]
struct Receipt<'a> {
    database: &'a str,
    phase: Phase,
    snapshot_sha256: Option<&'a str>,
}

fn record(job: &Path, database: &str, phase: Phase, digest: Option<&str>) -> Result<(), AppError> {
    let bytes = serde_json::to_vec(&Receipt {
        database,
        phase,
        snapshot_sha256: digest,
    })
    .map_err(|_| AppError::internal("serialize rehearsal receipt"))?;
    durable::replace(&job.join("receipt.json"), &bytes).map_err(AppError::io)
}

#[derive(Debug, Serialize)]
pub(super) struct Report {
    before: DatabasePreflight,
    after: DatabasePreflight,
    snapshot_sha256: String,
    clone_removed: bool,
}

fn arguments(port: u16, database: &str) -> Vec<OsString> {
    [
        "--host=127.0.0.1".to_owned(),
        format!("--port={port}"),
        "--username=mash".to_owned(),
        format!("--dbname={database}"),
        "--no-password".to_owned(),
    ]
    .map(OsString::from)
    .to_vec()
}

async fn digest(path: &Path) -> Result<String, AppError> {
    let path = path.to_owned();
    crate::blocking(move || {
        use sha2::Digest as _;
        use std::io::Read as _;
        let mut file = std::fs::File::open(path).map_err(AppError::io)?;
        let mut hash = sha2::Sha256::new();
        let mut buffer = vec![0_u8; 64 * 1024];
        loop {
            let read = file.read(&mut buffer).map_err(AppError::io)?;
            if read == 0 {
                break;
            }
            hash.update(&buffer[..read]);
        }
        Ok(hex::encode(hash.finalize()))
    })
    .await
}

async fn capture(database: &Database, dump: &Path) -> Result<String, AppError> {
    let mut dump_arguments = arguments(database.port, "mash");
    dump_arguments.extend([
        "--format=custom".into(),
        "--file".into(),
        dump.as_os_str().to_owned(),
    ]);
    database
        .tools()
        .run("pg_dump", &dump_arguments, &database.environment(), LONG)
        .await?;
    let written = dump.to_owned();
    crate::blocking(move || crate::platform::sync_file(&written).map_err(AppError::io)).await?;
    digest(dump).await
}

pub(super) async fn run(
    directory: &Path,
    candidate: &Path,
    job: &Path,
) -> Result<Report, AppError> {
    let before = super::inspect(directory, candidate).await?;
    let database = Database::read(directory)?;
    let mut random = [0_u8; 12];
    getrandom::fill(&mut random).map_err(|_| AppError::internal("create rehearsal identifier"))?;
    let clone = format!("mash_deploy_rehearsal_{}", hex::encode(random));
    let mut builder = std::fs::DirBuilder::new();
    crate::platform::private_directory(&mut builder);
    builder.create(job).map_err(AppError::io)?;
    record(job, &clone, Phase::Capturing, None)?;
    let dump = job.join("history.dump");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    crate::platform::private_file(&mut options);
    drop(options.open(&dump).map_err(AppError::io)?);
    let mut created = false;
    let mut snapshot = None;
    let result = async {
        let tools = database.tools();
        snapshot = Some(capture(&database, &dump).await?);
        record(job, &clone, Phase::Creating, snapshot.as_deref())?;
        let create = format!("CREATE DATABASE {clone} TEMPLATE template0");
        let create_arguments = super::super::cluster::psql_arguments(
            database.port,
            "postgres",
            &["--no-password", "--command", &create],
        );
        tools
            .run("psql", &create_arguments, &database.environment(), LONG)
            .await?;
        created = true;
        record(job, &clone, Phase::Restoring, snapshot.as_deref())?;
        let mut restore = arguments(database.port, &clone);
        restore.extend(["--exit-on-error".into(), dump.as_os_str().to_owned()]);
        tools
            .run("pg_restore", &restore, &database.environment(), LONG)
            .await?;
        let copied = super::run_candidate(
            directory,
            candidate,
            Some(&clone),
            DatabaseOperation::Inspect,
        )
        .await?;
        if copied.installed_schema != before.installed_schema
            || copied.pending_migrations != before.pending_migrations
        {
            return Err(AppError::conflict(
                "source schema changed during rehearsal capture; deployment stopped",
            ));
        }
        record(job, &clone, Phase::Rehearsing, snapshot.as_deref())?;
        let after = super::run_candidate(
            directory,
            candidate,
            Some(&clone),
            DatabaseOperation::Rehearse,
        )
        .await?;
        if !after.pending_migrations.is_empty()
            || after.installed_schema != Some(before.candidate_schema)
        {
            return Err(AppError::shared(
                "candidate did not finish all rehearsed migrations",
            ));
        }
        Ok(after)
    }
    .await;
    // Drop only after an acknowledged successful CREATE of this random name.
    // An ambiguous CREATE remains in the receipt for explicit inspection.
    if created {
        record(job, &clone, Phase::Cleaning, snapshot.as_deref())?;
        let drop = format!("DROP DATABASE {clone} WITH (FORCE)");
        let arguments = super::super::cluster::psql_arguments(
            database.port,
            "postgres",
            &["--no-password", "--command", &drop],
        );
        database
            .tools()
            .run("psql", &arguments, &database.environment(), LONG)
            .await?;
    }
    durable::remove_file(&dump).map_err(AppError::io)?;
    if created {
        record(job, &clone, Phase::Cleaned, snapshot.as_deref())?;
    }
    let after = result?;
    let snapshot_sha256 =
        snapshot.ok_or_else(|| AppError::internal("rehearsal snapshot digest is missing"))?;
    Ok(Report {
        before,
        after,
        snapshot_sha256,
        clone_removed: true,
    })
}

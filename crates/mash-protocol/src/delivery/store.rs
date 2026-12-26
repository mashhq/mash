//! The upload queue's database: one SQLite file whose transactions are the
//! queue's only durable steps.
//!
//! Every commit is synced before it returns (`synchronous=FULL`, with
//! `F_FULLFSYNC` on macOS as `File::sync_all` uses there). The service
//! binds a command's bytes to its sequence, so an enqueue that a power loss
//! rolled back after it was sent would hand that sequence to different
//! bytes, which the service refuses for good.
use super::{Delivery, GENERATION};
use mash_ingest::ingestion::Outcome;
use mash_model::AppError;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::{Path, PathBuf};

pub(super) const FILE: &str = "queue.sqlite3";
/// The layout below; a database recording another is refused untouched.
const VERSION: i64 = 1;
const BUSY: std::time::Duration = std::time::Duration::from_secs(5);

const SCHEMA: &str = "
CREATE TABLE delivery(id INTEGER PRIMARY KEY CHECK (id = 1), record TEXT NOT NULL) STRICT;
CREATE TABLE jobs(
    first INTEGER PRIMARY KEY,
    last INTEGER NOT NULL,
    bytes INTEGER NOT NULL,
    checkpoint TEXT,
    base TEXT,
    delta INTEGER NOT NULL
) STRICT;
CREATE TABLE commands(sequence INTEGER PRIMARY KEY, upload BLOB NOT NULL) STRICT;
CREATE TABLE checkpoints(source TEXT PRIMARY KEY, stamp TEXT NOT NULL) STRICT, WITHOUT ROWID;
CREATE TABLE bases(source TEXT PRIMARY KEY, base TEXT NOT NULL) STRICT, WITHOUT ROWID;
";

pub(super) fn path(directory: &Path) -> PathBuf {
    directory.join(FILE)
}

/// The writer's connection, creating the database private to its owner.
pub(super) fn open(directory: &Path) -> Result<Connection, AppError> {
    let path = path(directory);
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(false).append(true);
    mash_model::platform::private_file(&mut options);
    drop(options.open(&path).map_err(AppError::io)?);
    let connection = Connection::open(&path).map_err(AppError::database)?;
    connection.busy_timeout(BUSY).map_err(AppError::database)?;
    // Only takes effect while the database has no table.
    connection
        .pragma_update(None, "auto_vacuum", "INCREMENTAL")
        .map_err(AppError::database)?;
    let mode: String = connection
        .pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))
        .map_err(AppError::database)?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(AppError::database_data(
            "the upload queue's database cannot use its write-ahead log",
        ));
    }
    connection
        .execute_batch(
            "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA journal_size_limit=67108864;",
        )
        .map_err(AppError::database)?;
    Ok(connection)
}

/// A reader's connection, or `None` when no database exists. It never creates one.
pub(super) fn read_only(directory: &Path) -> Result<Option<Connection>, AppError> {
    let path = path(directory);
    if !path.is_file() {
        return Ok(None);
    }
    let connection = Connection::open_with_flags(
        &path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(AppError::database)?;
    connection.busy_timeout(BUSY).map_err(AppError::database)?;
    Ok(Some(connection))
}

/// Whether the database holds a queue: its layout and delivery row are
/// written by the one transaction that creates or imports it.
pub(super) fn holds_queue(connection: &Connection) -> Result<bool, AppError> {
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .map_err(AppError::database)?;
    match version {
        0 => Ok(false),
        VERSION => Ok(true),
        _ => Err(AppError::configuration(
            "the upload queue was written by a newer release of Mash; install that release",
        )),
    }
}

pub(super) fn create(connection: &Connection) -> Result<(), AppError> {
    connection
        .execute_batch(SCHEMA)
        .map_err(AppError::database)?;
    connection
        .pragma_update(None, "user_version", VERSION)
        .map_err(AppError::database)
}

pub(super) fn delivery(connection: &Connection) -> Result<Option<Delivery>, AppError> {
    let record: Option<String> = connection
        .query_row("SELECT record FROM delivery", [], |row| row.get(0))
        .optional()
        .map_err(AppError::database)?;
    record
        .map(|record| serde_json::from_str(&record).map_err(|_| invalid()))
        .transpose()
}

pub(super) fn save_delivery(connection: &Connection, delivery: &Delivery) -> Result<(), AppError> {
    connection
        .execute(
            "INSERT OR REPLACE INTO delivery VALUES (1, ?1)",
            [json(delivery)?],
        )
        .map_err(AppError::database)?;
    Ok(())
}

/// A new installation identity with nothing sent or acknowledged.
pub(super) fn fresh(target: &str) -> Result<Delivery, AppError> {
    let mut random = [0u8; 32];
    getrandom::fill(&mut random)
        .map_err(|_| AppError::internal("could not create ingestion identity"))?;
    Ok(Delivery {
        generation: GENERATION,
        target: target.into(),
        instance: blake3::hash(&random).to_hex().to_string(),
        acknowledged: 0,
        history_revision: 0,
        last_digest: String::new(),
        last_outcome: Outcome::Applied,
    })
}

/// Forget everything the queue recorded, as for an earlier history database.
pub(super) fn clear(connection: &Connection) -> Result<(), AppError> {
    connection
        .execute_batch(
            "DELETE FROM commands; DELETE FROM jobs; DELETE FROM checkpoints; DELETE FROM bases;",
        )
        .map_err(AppError::database)
}

/// Return the pages of drained commands to the filesystem once enough are free.
#[tracing::instrument(name = "delivery_reclaim", skip_all)]
pub(super) fn reclaim(connection: &Connection) -> Result<(), AppError> {
    const PAGES: i64 = 256;
    let free: i64 = connection
        .pragma_query_value(None, "freelist_count", |row| row.get(0))
        .map_err(AppError::database)?;
    if free >= PAGES {
        // Each step frees one page, so it runs until it has stepped through.
        let mut statement = connection
            .prepare("PRAGMA incremental_vacuum")
            .map_err(AppError::database)?;
        let mut rows = statement.query([]).map_err(AppError::database)?;
        while rows.next().map_err(AppError::database)?.is_some() {}
    }
    Ok(())
}

pub(super) fn json(value: &impl serde::Serialize) -> Result<String, AppError> {
    serde_json::to_string(value).map_err(|_| AppError::internal("could not encode upload state"))
}

pub(super) fn signed(value: u64) -> Result<i64, AppError> {
    i64::try_from(value).map_err(|_| AppError::usage("upload sequence exhausted"))
}

pub(super) fn unsigned(value: i64) -> Result<u64, AppError> {
    u64::try_from(value).map_err(|_| invalid())
}

pub(super) fn invalid() -> AppError {
    AppError::database_data("invalid upload queue database")
}

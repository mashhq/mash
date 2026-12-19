//! Canonical history owned by the Mash service.
use crate::shared::server::Identity;
use crate::{AppError, ErrorKind};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgSslMode};
use sqlx::{ConnectOptions, PgPool, Postgres, Transaction};
use std::{str::FromStr, time::Duration};

mod activity;
mod annotations;
pub use annotations::{
    Boundaries, Decided, DialogueRow, Kept as KeptAnnotation, KeptNote, PlanRow, RunRow, RunTotals,
    StoredNote, Wanted,
};
mod archive;
mod catalog;
mod chapter_names;
pub use chapter_names::{KeptNames, StoredNames};
mod chapters;
pub use chapters::ChapterSource;
mod coverage;
pub(super) mod derivation;
mod derived;
pub use catalog::SearchFact;
mod forget;
mod head;
mod supported;
pub use head::{Head, node_identity, now, token};
mod ingestion;
pub(crate) use ingestion::ReceiptOrigin;
mod interpretation;
mod locks;
mod model_requests;
pub use model_requests::{ModelRequest, ModelSpend};
mod preflight;
mod projects;
pub use preflight::{DatabasePreflight, preflight_database};
mod rehearsal;
pub use rehearsal::rehearse_database;
mod reading;
mod records;
mod references;
pub mod report_writing;
mod rows;
mod search;
mod starting;
mod statements;
pub use statements::{Statement, TopStatements, top_statements};
mod tool_activity;
mod topics;
pub use topics::{
    DIALOGUE_GROUPING, DIALOGUE_KEYWORDS, DIALOGUE_PREPARATION, DialogueCertificate, DialogueInput,
    DialogueMember, DialogueSnapshot, DialogueSource, HierarchyRow, MappingDisposition, NewPhrase,
    PhraseKey, StoredPhrase, StoredTopics, TopicKind, TopicMapping, TopicName, TopicRow, chat_key,
};
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod transcript;
mod turns;
pub mod usage;
mod value;
mod writing;
pub use writing::{Written, replace_chat};
pub mod analytics;

#[cfg(test)]
mod tests;

static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

/// PostgreSQL schema installed by this build's embedded migrations.
pub fn schema_version() -> i64 {
    MIGRATIONS
        .iter()
        .map(|migration| migration.version)
        .max()
        .unwrap_or_default()
}

fn connection_options(url: &str) -> Result<PgConnectOptions, AppError> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|_| AppError::configuration("invalid PostgreSQL connection URL"))?;
    let mut options = PgConnectOptions::from_str(url)
        .map_err(|_| AppError::configuration("invalid PostgreSQL connection URL"))?;
    if !parsed
        .query_pairs()
        .any(|(key, _)| key == "sslmode" || key == "ssl-mode")
    {
        let host = options.get_host();
        let loopback = host == "localhost"
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
            || options.get_socket().is_some();
        options = options.ssl_mode(if loopback {
            PgSslMode::Disable
        } else {
            PgSslMode::VerifyFull
        });
    }
    Ok(options
        .application_name("mash-server")
        .disable_statement_logging())
}

/// A bounded PostgreSQL connection pool. Credentials never cross the service API.
#[derive(Clone)]
pub struct HistoryStore {
    pool: PgPool,
    analytics_pool: Option<PgPool>,
    #[cfg(any(test, feature = "test-support"))]
    test_database: Option<std::sync::Arc<testing::Database>>,
}

/// Database failures omit server messages, SQL and row values because those can
/// contain credentials or private history. SQLSTATE alone is safe to diagnose.
pub(super) fn database(error: sqlx::Error) -> AppError {
    let message = error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code);
    let deadlock = message.as_deref() == Some("40P01");
    if message.as_deref() == Some("MSH01") {
        return AppError::schema(
            "history writer is superseded. Restart Mash with the current build",
        );
    }
    let retryable = matches!(
        error,
        sqlx::Error::Io(_) | sqlx::Error::PoolTimedOut | sqlx::Error::PoolClosed
    ) || message
        .as_deref()
        .is_some_and(|code| code.starts_with("08") || code == "40001" || code == "40P01");
    let detail = message.map_or_else(
        || "history database request failed".to_owned(),
        |code| format!("history database request failed (SQLSTATE {code})"),
    );
    drop(error);
    let error = AppError::new(5, ErrorKind::Database, detail, retryable);
    if deadlock {
        error.with_transaction_abort(mash_model::TransactionAbort::Deadlock)
    } else {
        error
    }
}

/// The writer pool. Each connection advertises this build's schema, which the
/// migration guards use to fence older pools.
async fn connect(options: PgConnectOptions) -> Result<PgPool, AppError> {
    PgPoolOptions::new()
        .max_connections(12)
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(|connection, _| {
            Box::pin(async move {
                // This is the build's embedded version, never a value read
                // from the database.
                sqlx::query("SELECT set_config('mash.writer_schema',$1,false)")
                    .bind(schema_version().to_string())
                    .execute(&mut *connection)
                    .await?;
                // SQLx's ledger is unqualified. Keep it in public even
                // when the login itself is named like the mash schema.
                sqlx::query("SET search_path = public")
                    .execute(&mut *connection)
                    .await?;
                sqlx::query("SET statement_timeout = '30s'")
                    .execute(&mut *connection)
                    .await?;
                sqlx::query("SET idle_in_transaction_session_timeout = '30s'")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect_with(options)
        .await
        .map_err(database)
}

async fn migrate(pool: &PgPool, migrations: &sqlx::migrate::Migrator) -> Result<(), AppError> {
    let mut connection = pool.acquire().await.map_err(database)?;
    // This startup-only connection is never reused, including when its future
    // is cancelled or SQLx exits while holding the migration advisory lock.
    connection.close_on_drop();
    sqlx::query("SET statement_timeout = '30min'")
        .execute(&mut *connection)
        .await
        .map_err(database)?;
    migrations
        // The connection is already acquired. SQLx's direct entry point also
        // avoids its generic Acquire future's cross-crate Send limitation.
        .run_direct(None, &mut *connection, false)
        .await
        .map_err(|_| AppError::schema("history database migration failed"))
}

impl HistoryStore {
    #[cfg(any(test, feature = "test-support"))]
    pub fn unavailable() -> Self {
        Self {
            test_database: None,
            analytics_pool: None,
            pool: PgPoolOptions::new()
                .acquire_timeout(Duration::from_millis(100))
                .connect_lazy_with(
                    PgConnectOptions::new()
                        .host("127.0.0.1")
                        .port(1)
                        .disable_statement_logging(),
                ),
        }
    }

    /// Explicit startup migration, after waiting a bounded time for a
    /// database that is still starting. Health checks and ordinary reads use `ping`.
    pub async fn open(url: &str) -> Result<Self, AppError> {
        let options = connection_options(url)?;
        starting::accepting(&options, starting::LIMIT).await?;
        let pool = connect(options).await?;
        supported::refuse(&pool).await?;
        migrate(&pool, &MIGRATIONS).await?;
        let store = Self {
            pool,
            analytics_pool: None,
            #[cfg(any(test, feature = "test-support"))]
            test_database: None,
        };
        activity::record_versions(&store.pool).await?;
        references::backfill(&store).await?;
        Ok(store)
    }

    pub async fn ping(&self) -> Result<(), AppError> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map_err(database)?;
        Ok(())
    }

    /// Start a transaction serialized against other writes to this machine.
    /// The caller commits history and its receipt together.
    pub(super) async fn write(
        &self,
        identity: &Identity,
    ) -> Result<Transaction<'_, Postgres>, AppError> {
        let mut transaction = self.pool.begin().await.map_err(database)?;
        let exists = sqlx::query_scalar::<_, String>(MACHINE_LOCK)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .fetch_optional(&mut *transaction)
            .await
            .map_err(database)?;
        if exists.is_none() {
            return Err(AppError::configuration(
                "machine is not admitted to this history database",
            ));
        }
        Ok(transaction)
    }

    /// `write` for a transaction that handles a whole chat or more (an
    /// ingestion command, an archive import, a retirement), whose statements
    /// get the bulk limit once the machine lock is held. Waiting for that
    /// lock keeps the pool's 30 seconds.
    pub(super) async fn write_bulk(
        &self,
        identity: &Identity,
    ) -> Result<Transaction<'_, Postgres>, AppError> {
        let mut transaction = self.write(identity).await?;
        bulk_limits(&mut transaction).await?;
        Ok(transaction)
    }
}

/// Lock one machine's row (`$1` group, `$2` machine) for a transaction that
/// writes its history or ingestion receipts. Every such writer takes it, so
/// two writers of one machine serialize, and so do a writer and the
/// machine's retirement, whose delete needs the row's strongest lock. Its
/// records have a lock of their own (`locks.rs`).
/// `NO KEY UPDATE` rather than `UPDATE`: only a change to the row's key
/// (none is ever made) or its deletion needs the stronger lock, and the
/// weaker one leaves a foreign-key check from another transaction, such as
/// a usage event's insert, free to proceed instead of waiting for the whole
/// write, which for a large chat can take minutes.
const MACHINE_LOCK: &str =
    "SELECT node_id FROM mash.machines WHERE group_id=$1 AND node_id=$2 FOR NO KEY UPDATE";

/// How long one statement may run when it handles a whole chat. Committing a
/// source rewrites its chat: deleting the old rows cascades through every
/// message, payload, tool call and derived row, and reading the chat back for
/// the search index reads every message. For a chat of thousands of messages
/// either can take minutes while the disk is busy; 30 seconds failed such a
/// commit on every attempt, which held back every upload queued behind it.
/// The service's 30-minute bound on an ingestion request stays the outer limit.
const BULK_STATEMENT_LIMIT: &str = "10min";
/// Waiting for a lock stays as short as for any other statement, so a bulk
/// transaction never queues for minutes behind another writer.
const LOCK_LIMIT: &str = "30s";

/// Give the rest of this transaction the bulk statement limit. Both settings
/// end with the transaction, so the pooled connection keeps 30 seconds.
async fn bulk_limits(connection: &mut sqlx::PgConnection) -> Result<(), AppError> {
    sqlx::query(
        "SELECT set_config('statement_timeout',$1,true),set_config('lock_timeout',$2,true)",
    )
    .bind(BULK_STATEMENT_LIMIT)
    .bind(LOCK_LIMIT)
    .execute(connection)
    .await
    .map_err(database)?;
    Ok(())
}

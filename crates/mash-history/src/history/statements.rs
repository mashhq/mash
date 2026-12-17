//! The service's own diagnosis of its history database: the statement
//! statistics `pg_stat_statements` keeps (schema 55), and the plans of slow
//! analytical queries `auto_explain` logs when `[diagnostics]` asks for
//! them. Both hold statement text, which is history: the statistics are reset
//! after every forget and usage clear, read only with the history owner's
//! credential, and the analytical reader never sees either.
use super::{HistoryStore, connection_options, database};
use crate::AppError;
use serde::Serialize;
use sqlx::{Connection, PgConnection, PgPool};

/// The schema the statistics' functions are in, when they are kept, the
/// owner may reset them and the module is loaded: `None` otherwise.
const KEPT: &str = "
SELECT pg_catalog.quote_ident(n.nspname) FROM pg_catalog.pg_extension e
JOIN pg_catalog.pg_namespace n ON n.oid=e.extnamespace
JOIN pg_catalog.pg_proc p ON p.pronamespace=n.oid AND p.proname='pg_stat_statements_reset'
WHERE e.extname='pg_stat_statements'
  AND pg_catalog.current_setting('pg_stat_statements.max',true) IS NOT NULL
  AND pg_catalog.has_function_privilege(p.oid,'EXECUTE')
LIMIT 1";

/// Most statements one report lists.
const TOP_LIMIT: i64 = 50;
/// Characters of one statement's normalized text in a report.
const TEXT_LIMIT: i32 = 2000;

async fn kept(connection: &mut PgConnection) -> Result<Option<String>, AppError> {
    sqlx::query_scalar(KEPT)
        .fetch_optional(connection)
        .await
        .map_err(database)
}

impl HistoryStore {
    /// Forget the statement statistics after a forget or a usage clear has
    /// committed: their text can name what was removed. Nothing to do where
    /// they are not kept.
    pub(super) async fn reset_statements(&self) -> Result<(), AppError> {
        reset(&self.pool).await
    }
}

pub(super) async fn reset(pool: &PgPool) -> Result<(), AppError> {
    let mut connection = pool.acquire().await.map_err(database)?;
    if let Some(schema) = kept(&mut connection).await? {
        // A quoted identifier read from the catalog, never a request value.
        // The module's shared statistics span the PostgreSQL server. A Mash
        // forget clears this history database, never another database's log.
        let reset = format!(
            "SELECT {schema}.pg_stat_statements_reset(0::oid,
             (SELECT oid FROM pg_catalog.pg_database
              WHERE datname=pg_catalog.current_database()),0::bigint)::text"
        );
        sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(reset))
            .fetch_one(&mut *connection)
            .await
            .map_err(database)?;
    }
    Ok(())
}

/// One statement's totals since the statistics were last reset.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub struct Statement {
    pub calls: i64,
    pub total_ms: f64,
    pub mean_ms: f64,
    pub max_ms: f64,
    pub rows: i64,
    pub shared_blocks_hit: i64,
    pub shared_blocks_read: i64,
    pub temp_blocks_written: i64,
    /// The text PostgreSQL normalized, constants replaced by `$n`, cut short.
    pub query: String,
}

/// What `mash-server --top-statements` prints.
#[derive(Debug, Serialize)]
pub struct TopStatements {
    /// False where PostgreSQL does not keep them; `next` says how to.
    pub kept: bool,
    /// Earliest start among this database's currently retained statements.
    pub since: Option<String>,
    pub statements: Vec<Statement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<&'static str>,
}

/// The history database's statements that took the most time, read with the
/// owner's credential on one connection. It never migrates or writes.
pub async fn top_statements(url: &str, limit: i64) -> Result<TopStatements, AppError> {
    let limit = limit.clamp(1, TOP_LIMIT);
    let mut connection = PgConnection::connect_with(&connection_options(url)?)
        .await
        .map_err(database)?;
    let Some(schema) = kept(&mut connection).await? else {
        return Ok(TopStatements {
            kept: false,
            since: None,
            statements: Vec::new(),
            next: Some(
                "Start PostgreSQL with shared_preload_libraries=pg_stat_statements, as the Mash service does, and start mash-server once so it creates the module",
            ),
        });
    };
    let since: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT min(stats_since)::text FROM {schema}.pg_stat_statements(true)
         WHERE dbid=(SELECT oid FROM pg_catalog.pg_database
                     WHERE datname=pg_catalog.current_database())"
    )))
    .fetch_one(&mut connection)
    .await
    .map_err(database)?;
    let statements: Vec<Statement> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT calls,total_exec_time AS total_ms,mean_exec_time AS mean_ms,max_exec_time AS max_ms,rows,
                shared_blks_hit AS shared_blocks_hit,shared_blks_read AS shared_blocks_read,
                temp_blks_written AS temp_blocks_written,left(coalesce(query,''),$2) AS query
         FROM {schema}.pg_stat_statements(true)
         WHERE dbid=(SELECT oid FROM pg_catalog.pg_database WHERE datname=pg_catalog.current_database())
         ORDER BY total_exec_time DESC LIMIT $1"
    )))
    .bind(limit)
    .bind(TEXT_LIMIT)
    .fetch_all(&mut connection)
    .await
    .map_err(database)?;
    connection.close().await.map_err(database)?;
    Ok(TopStatements {
        kept: true,
        since,
        statements,
        next: None,
    })
}

/// The reader's own settings for `auto_explain`, in this database: none, or
/// the module loaded in each of its sessions with the plan of a statement
/// slower than `over_ms` logged, without timing every node and without its
/// parameters.
fn explained(over_ms: Option<u32>) -> Vec<String> {
    over_ms.map_or_else(Vec::new, |over_ms| {
        vec![
            "auto_explain.log_analyze=off".to_owned(),
            format!("auto_explain.log_min_duration={over_ms}"),
            "auto_explain.log_parameter_max_length=0".to_owned(),
            "session_preload_libraries=auto_explain".to_owned(),
        ]
    })
}

/// Bring the reader's settings in line with `[diagnostics]`, before its
/// first session. Changes nothing, and needs no privilege, when they already
/// agree, so an unchanged configuration never alters a role.
pub(super) async fn explain_analytics(pool: &PgPool, over_ms: Option<u32>) -> Result<(), AppError> {
    let wanted = explained(over_ms);
    let mut connection = pool.acquire().await.map_err(database)?;
    let mut current: Vec<String> = sqlx::query_scalar(
        "SELECT setting FROM pg_catalog.pg_db_role_setting s
         CROSS JOIN LATERAL unnest(s.setconfig) setting
         WHERE s.setrole=(SELECT oid FROM pg_catalog.pg_roles WHERE rolname='mash_analytics_reader')
           AND s.setdatabase=(SELECT oid FROM pg_catalog.pg_database WHERE datname=pg_catalog.current_database())
           AND (setting LIKE 'auto\\_explain.%' OR setting LIKE 'session\\_preload\\_libraries=%')",
    )
    .fetch_all(&mut *connection)
    .await
    .map_err(database)?;
    current.sort();
    if current == wanted {
        return Ok(());
    }
    let mut changes: Vec<String> = current
        .iter()
        .filter_map(|setting| setting.split_once('='))
        .map(|(name, _)| format!("RESET {name}"))
        .collect();
    changes.extend(wanted.iter().map(|setting| {
        let (name, value) = setting.split_once('=').unwrap_or((setting, ""));
        format!("SET {name} = ''{value}''")
    }));
    let mut transaction = connection.begin().await.map_err(database)?;
    for change in changes {
        // Names and values are this file's constants and a validated
        // integer; ALTER ROLE takes no parameters.
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DO $$ BEGIN EXECUTE pg_catalog.format('ALTER ROLE mash_analytics_reader IN DATABASE %I {change}', pg_catalog.current_database()); END $$"
        )))
        .execute(&mut *transaction)
        .await
        .map_err(|error| {
            if error.as_database_error().and_then(sqlx::error::DatabaseError::code).as_deref() == Some("42501") {
                AppError::configuration("[diagnostics] explain_analytics_over_ms needs the history database's owner to be a superuser, as the Mash service's is")
            } else {
                database(error)
            }
        })?;
    }
    transaction.commit().await.map_err(database)
}

#[cfg(test)]
mod tests;

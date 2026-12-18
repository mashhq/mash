//! Database privileges and transaction-bound authorization for analytical SQL.
use super::trace::{TracePhase, phase};
use crate::{
    AppError,
    history::{HistoryStore, connection_options, database, token},
};
use sqlx::{
    Connection, PgConnection, PgPool, Postgres, pool::PoolConnection, postgres::PgPoolOptions,
};
use std::time::Duration;

const PRIVILEGE_GUIDANCE: &str = "analytics login privileges do not match the restricted reader contract. Create mash_analytics_reader as deployment/compose/postgres-init.sh does, as the database administrator";

const RESTRICTED_LOGIN: &str = "
SELECT current_user='mash_analytics_reader' AND session_user=current_user
   AND NOT (rolsuper OR rolcreatedb OR rolcreaterole OR rolreplication OR rolbypassrls)
   AND NOT EXISTS(SELECT 1 FROM pg_catalog.pg_auth_members WHERE member=r.oid)
   AND NOT pg_catalog.has_schema_privilege(current_user,'mash','USAGE')
   AND NOT pg_catalog.has_schema_privilege(current_user,'mash_analytics_v1','CREATE')
   AND (pg_catalog.to_regnamespace('mash_diagnostics') IS NULL
        OR NOT pg_catalog.has_schema_privilege(current_user,'mash_diagnostics','USAGE'))
FROM pg_catalog.pg_roles r WHERE rolname=current_user";

const AUTHORIZE: &str = "
INSERT INTO mash.analytics_context(
    backend_pid,backend_start,transaction_start,request_id,group_id,nodes,expires_at)
SELECT pid,backend_start,xact_start,$2,$3,$4,
       pg_catalog.clock_timestamp()+($5::bigint*interval '1 millisecond')
FROM pg_catalog.pg_stat_activity
WHERE pid=$1 AND datname=current_database() AND usename='mash_analytics_reader'
  AND xact_start IS NOT NULL AND state='idle in transaction'
ON CONFLICT(backend_pid) DO UPDATE SET
    backend_start=excluded.backend_start,transaction_start=excluded.transaction_start,
    request_id=excluded.request_id,group_id=excluded.group_id,nodes=excluded.nodes,
    expires_at=excluded.expires_at";

pub struct AnalyticsSession {
    connection: PoolConnection<Postgres>,
    owner: PgPool,
    request: String,
    active: bool,
}

impl AnalyticsSession {
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.connection
    }

    pub async fn finish(mut self) -> Result<(), AppError> {
        sqlx::query("ROLLBACK")
            .execute(&mut *self.connection)
            .await
            .map_err(database)?;
        clear(&self.owner, &self.request).await?;
        self.active = false;
        Ok(())
    }
}

impl Drop for AnalyticsSession {
    fn drop(&mut self) {
        if self.active {
            // A cancelled query must never return a transaction with an old
            // authorization context to the pool.
            self.connection.close_on_drop();
            let owner = self.owner.clone();
            let request = self.request.clone();
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                runtime.spawn(async move {
                    let _ =
                        tokio::time::timeout(Duration::from_secs(5), clear(&owner, &request)).await;
                });
            }
        }
    }
}

async fn clear(owner: &PgPool, request: &str) -> Result<(), AppError> {
    sqlx::query("DELETE FROM mash.analytics_context WHERE request_id=$1")
        .bind(request)
        .execute(owner)
        .await
        .map_err(database)?;
    Ok(())
}

impl HistoryStore {
    pub async fn open_with_analytics(url: &str, reader_url: &str) -> Result<Self, AppError> {
        Self::open_for_service(url, reader_url, None).await
    }

    /// `open_with_analytics`, with the reader's statements slower than
    /// `explain_over_ms` explained in PostgreSQL's log (`[diagnostics]`).
    pub async fn open_for_service(
        url: &str,
        reader_url: &str,
        explain_over_ms: Option<u32>,
    ) -> Result<Self, AppError> {
        let mut history = Self::open(url).await?;
        crate::history::statements::explain_analytics(&history.pool, explain_over_ms).await?;
        let options = connection_options(reader_url)?.application_name("mash-analytics");
        if options.get_username() != "mash_analytics_reader" {
            return Err(AppError::configuration(
                "analytics database must authenticate as mash_analytics_reader",
            ));
        }
        // Pool after-connect failures are retried and eventually become a generic
        // timeout. Check once directly so invalid grants give actionable guidance.
        tokio::time::timeout(Duration::from_secs(10), async {
            let mut connection = PgConnection::connect_with(&options).await?;
            configure_reader(&mut connection).await?;
            connection.close().await
        })
        .await
        .unwrap_or(Err(sqlx::Error::PoolTimedOut))
        .map_err(|error| {
            if matches!(&error, sqlx::Error::Protocol(message) if message == PRIVILEGE_GUIDANCE) {
                AppError::configuration(PRIVILEGE_GUIDANCE)
            } else {
                database(error)
            }
        })?;
        let pool = PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(10))
            .after_connect(|connection, _| Box::pin(configure_reader(connection)))
            .connect_with(options)
            .await
            .map_err(database)?;
        let canonical: String = sqlx::query_scalar("SELECT id::text FROM mash.analytics_identity")
            .fetch_one(&history.pool)
            .await
            .map_err(database)?;
        let reader: String =
            sqlx::query_scalar("SELECT id::text FROM mash_analytics_v1.database_identity")
                .fetch_one(&pool)
                .await
                .map_err(database)?;
        if canonical != reader {
            return Err(AppError::configuration(
                "analytics login must connect to the history database",
            ));
        }
        history.analytics_pool = Some(pool);
        Ok(history)
    }

    pub async fn analytics_session(
        &self,
        group: &str,
        nodes: &[String],
        timeout_ms: u32,
    ) -> Result<AnalyticsSession, AppError> {
        if nodes.len() > 1024 || !(1..=120_000).contains(&timeout_ms) {
            return Err(AppError::usage("invalid analytical authorization bounds"));
        }
        let pool = self.analytics_pool.as_ref().ok_or_else(|| {
            AppError::configuration("configure the restricted analytics database login")
        })?;
        let connection = phase(TracePhase::ReaderAcquire, async {
            pool.acquire().await.map_err(database)
        })
        .await?;
        phase(
            TracePhase::Authorize,
            self.authorize_analytics(connection, group, nodes, timeout_ms),
        )
        .await
    }

    async fn authorize_analytics(
        &self,
        mut connection: PoolConnection<Postgres>,
        group: &str,
        nodes: &[String],
        timeout_ms: u32,
    ) -> Result<AnalyticsSession, AppError> {
        // Read PID before BEGIN. Installing context must precede the first
        // query snapshot of the repeatable-read transaction.
        let pid: i32 = sqlx::query_scalar("SELECT pg_catalog.pg_backend_pid()")
            .fetch_one(&mut *connection)
            .await
            .map_err(database)?;
        let mut session = AnalyticsSession {
            connection,
            owner: self.pool.clone(),
            request: token()?,
            active: true,
        };
        sqlx::query("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(session.connection())
            .await
            .map_err(database)?;
        sqlx::query(
            "DELETE FROM mash.analytics_context WHERE expires_at<pg_catalog.clock_timestamp()",
        )
        .execute(&self.pool)
        .await
        .map_err(database)?;
        let installed = sqlx::query(AUTHORIZE)
            .bind(pid)
            .bind(&session.request)
            .bind(group)
            .bind(nodes)
            .bind(i64::from(timeout_ms))
            .execute(&self.pool)
            .await
            .map_err(database)?;
        if installed.rows_affected() != 1 {
            return Err(AppError::configuration(
                "history owner cannot authorize the analytics reader session",
            ));
        }
        // Scope parameters can select one turn or the entire history. A generic
        // prepared plan cannot specialize those membership and date predicates.
        sqlx::query("SELECT set_config('statement_timeout',$1,true),set_config('search_path','pg_catalog',true),set_config('TimeZone','UTC',true),set_config('work_mem','4MB',true),set_config('jit','off',true),set_config('plan_cache_mode','force_custom_plan',true)")
            .bind(format!("{timeout_ms}ms")).execute(session.connection()).await.map_err(database)?;
        Ok(session)
    }
}

async fn configure_reader(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
    let restricted: bool = sqlx::query_scalar(RESTRICTED_LOGIN)
        .fetch_one(&mut *connection)
        .await?;
    if !restricted {
        return Err(sqlx::Error::Protocol(PRIVILEGE_GUIDANCE.into()));
    }
    sqlx::query("SET statement_timeout='120s'")
        .execute(&mut *connection)
        .await?;
    sqlx::query("SET idle_in_transaction_session_timeout='30s'")
        .execute(connection)
        .await?;
    Ok(())
}

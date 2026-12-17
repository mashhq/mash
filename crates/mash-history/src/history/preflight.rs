//! Candidate-build checks that cannot migrate or modify the serving database.
use super::{AppError, MIGRATIONS, PgPoolOptions, connection_options, database};
use serde::Serialize;

/// A checked migration ledger, with no history, credentials or SQL in it.
/// Pending versions still require rehearsal on a disposable database clone.
#[derive(Debug, Serialize)]
pub struct DatabasePreflight {
    pub installed_schema: Option<i64>,
    pub candidate_schema: i64,
    pub pending_migrations: Vec<i64>,
}

#[derive(sqlx::FromRow)]
struct Applied {
    version: i64,
    success: bool,
    checksum: Vec<u8>,
}

fn validate(applied: &[Applied]) -> Result<DatabasePreflight, AppError> {
    let embedded: Vec<_> = MIGRATIONS.iter().collect();
    for (index, row) in applied.iter().enumerate() {
        let Some(expected) = embedded.get(index) else {
            return Err(AppError::schema(
                "database contains migrations this build does not support",
            ));
        };
        if row.version != expected.version {
            return Err(AppError::schema(format!(
                "migration ledger is not a supported prefix: expected {}, found {}",
                expected.version, row.version
            )));
        }
        if !row.success {
            return Err(AppError::schema(format!(
                "migration {} is unfinished",
                row.version
            )));
        }
        if row.checksum.as_slice() != expected.checksum.as_ref() {
            return Err(AppError::schema(format!(
                "migration {} checksum differs from this build",
                row.version
            )));
        }
    }
    Ok(DatabasePreflight {
        installed_schema: applied.last().map(|row| row.version),
        candidate_schema: super::schema_version(),
        pending_migrations: embedded
            .iter()
            .skip(applied.len())
            .map(|migration| migration.version)
            .collect(),
    })
}

/// Inspect the live ledger in one read-only snapshot. No migration API is
/// called, and an absent ledger is refused: deployment requires an existing
/// supported installation; first-run provisioning is a different operation.
pub async fn preflight_database(url: &str) -> Result<DatabasePreflight, AppError> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(std::time::Duration::from_secs(10))
        .connect_with(connection_options(url)?)
        .await
        .map_err(database)?;
    let result = inspect(&pool).await;
    pool.close().await;
    result
}

async fn inspect(pool: &sqlx::PgPool) -> Result<DatabasePreflight, AppError> {
    let mut transaction = pool.begin().await.map_err(database)?;
    sqlx::raw_sql(
        "SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY;
                   SET LOCAL statement_timeout = '10s'; SET LOCAL lock_timeout = '1s'",
    )
    .execute(&mut *transaction)
    .await
    .map_err(database)?;
    let recorded: bool =
        sqlx::query_scalar("SELECT pg_catalog.to_regclass('public._sqlx_migrations') IS NOT NULL")
            .fetch_one(&mut *transaction)
            .await
            .map_err(database)?;
    if !recorded {
        return Err(AppError::schema(
            "deployment preflight requires an existing migration ledger",
        ));
    }
    let applied: Vec<Applied> = sqlx::query_as(
        "SELECT version, success, checksum FROM public._sqlx_migrations ORDER BY version",
    )
    .fetch_all(&mut *transaction)
    .await
    .map_err(database)?;
    if applied.is_empty() {
        return Err(AppError::schema(
            "deployment preflight requires an installed history schema",
        ));
    }
    let report = validate(&applied)?;
    transaction.rollback().await.map_err(database)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
    async fn postgres_preflight_leaves_the_live_database_unchanged() {
        use crate::history::{HistoryStore, tests::scratch::Scratch};
        let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
        let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
        Scratch::run("mash_preflight", &url, &admin, async |scratch| {
            let empty = scratch.snapshot().await;
            assert!(preflight_database(&scratch.url).await.is_err());
            assert_eq!(scratch.snapshot().await, empty);
            let serving = HistoryStore::open(&scratch.url).await.unwrap();
            let before = scratch.snapshot().await;
            let report = preflight_database(&scratch.url).await.unwrap();
            assert_eq!(report.pending_migrations, [] as [i64; 0]);
            assert_eq!(
                report.installed_schema,
                Some(super::super::schema_version())
            );
            assert_eq!(scratch.snapshot().await, before);
            serving.ping().await.unwrap();
            sqlx::query(
                "UPDATE public._sqlx_migrations SET checksum = '\\x00'::bytea WHERE version = 23",
            )
            .execute(&scratch.administrator)
            .await
            .unwrap();
            let changed = scratch.snapshot().await;
            assert!(
                preflight_database(&scratch.url)
                    .await
                    .unwrap_err()
                    .error
                    .message
                    .contains("checksum")
            );
            assert_eq!(scratch.snapshot().await, changed);
            serving.ping().await.unwrap();
            serving.pool.close().await;
        })
        .await;
    }

    fn ledger() -> Vec<Applied> {
        MIGRATIONS
            .iter()
            .map(|migration| Applied {
                version: migration.version,
                success: true,
                checksum: migration.checksum.to_vec(),
            })
            .collect()
    }

    #[test]
    fn preflight_identifies_pending_versions_without_applying_them() {
        let mut applied = ledger();
        let last = applied.pop().unwrap();
        let report = validate(&applied).unwrap();
        assert_eq!(report.pending_migrations, [last.version]);
        assert_eq!(
            report.installed_schema,
            applied.last().map(|row| row.version)
        );
        assert_eq!(
            validate(&ledger()).unwrap().pending_migrations,
            [] as [i64; 0]
        );
    }

    #[test]
    fn preflight_refuses_changed_failed_missing_and_unsupported_migrations() {
        let mut changed = ledger();
        changed[0].checksum[0] ^= 1;
        assert!(
            validate(&changed)
                .unwrap_err()
                .error
                .message
                .contains("checksum")
        );
        let mut failed = ledger();
        failed[0].success = false;
        assert!(
            validate(&failed)
                .unwrap_err()
                .error
                .message
                .contains("unfinished")
        );
        let mut missing = ledger();
        missing.remove(0);
        assert!(validate(&missing).is_err());
        let mut earlier = ledger();
        earlier[0].version = 22;
        assert!(validate(&earlier).is_err());
        let mut newer = ledger();
        newer.push(Applied {
            version: super::super::schema_version() + 1,
            success: true,
            checksum: vec![],
        });
        assert!(validate(&newer).is_err());
    }
}

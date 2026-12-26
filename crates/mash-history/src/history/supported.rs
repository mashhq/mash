//! The history databases this build migrates in place: those Mash 0.5 or a
//! later release created, from schema 23 up to this build's own. Releases
//! through 0.4 built theirs in 22 steps on `TimescaleDB`, and 0.5 started over
//! in one step on stock `PostgreSQL`, so 0.5 is the required stop on the
//! upgrade path. A database from before it, or one a newer Mash has already
//! migrated past this build, is refused before anything is applied to it and
//! left exactly as it is.
use super::{AppError, PgPool, database};

/// The first schema this build's migrations contain: Mash 0.5's.
const FIRST: i64 = 23;
/// Where the upgrade guide explains the required stop.
const GUIDE: &str = "https://ragabond.ai/upgrades/#upgrade-path";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What to do with a database from Mash 0.4 or earlier, whose newest
/// recorded schema is `found`.
fn earlier(found: i64) -> String {
    format!(
        "The history database was created by Mash 0.4 or earlier (schema {found}) and was left unchanged. Mash {VERSION} upgrades history databases in place only from Mash 0.5 (schema {FIRST}) on: 0.5 is the required stop, and it does not read a 0.4 database either. Export the history with Mash 0.4 (`mash export DIRECTORY`), point this service at a new, empty database, then on each computer run `mash import DIRECTORY` before `mash index`. See {GUIDE}"
    )
}

/// What to do with a database a newer Mash has migrated to schema `found`.
fn later(found: i64) -> String {
    format!(
        "The history database is at schema {found}, which a newer Mash wrote, and was left unchanged. Mash {VERSION} reads schemas {FIRST} to {}. Install the Mash release that last started this service, or a newer one, and start the service again. See {GUIDE}",
        super::schema_version()
    )
}

/// Refuse a database whose migration ledger records a schema older than this
/// build's first or newer than its last, before anything is applied to it.
pub(super) async fn refuse(pool: &PgPool) -> Result<(), AppError> {
    let recorded: bool =
        sqlx::query_scalar("SELECT pg_catalog.to_regclass('public._sqlx_migrations') IS NOT NULL")
            .fetch_one(pool)
            .await
            .map_err(database)?;
    if !recorded {
        return Ok(());
    }
    let (earliest, latest): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT max(version) FILTER(WHERE version<$1),max(version) FROM public._sqlx_migrations",
    )
    .bind(FIRST)
    .fetch_one(pool)
    .await
    .map_err(database)?;
    if let Some(found) = earliest {
        return Err(AppError::schema(earlier(found)));
    }
    match latest {
        Some(found) if found > super::schema_version() => Err(AppError::schema(later(found))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_schema_is_the_oldest_embedded_migration() {
        let oldest = super::super::MIGRATIONS
            .iter()
            .map(|migration| migration.version)
            .min();
        assert_eq!(oldest, Some(FIRST));
    }

    #[test]
    fn clients_report_the_newest_embedded_migration() {
        assert_eq!(
            super::super::schema_version(),
            mash_protocol::POSTGRES_SCHEMA
        );
    }

    #[test]
    fn refusals_name_the_versions_the_required_stop_and_what_to_run() {
        let message = earlier(22);
        for expected in [
            "Mash 0.4 or earlier (schema 22)",
            "left unchanged",
            "Mash 0.5 (schema 23)",
            "required stop",
            "mash export DIRECTORY",
            "mash import DIRECTORY",
            GUIDE,
        ] {
            assert!(message.contains(expected), "{expected}: {message}");
        }
        let newer = super::super::schema_version() + 1;
        let message = later(newer);
        for expected in [
            format!("schema {newer}"),
            "left unchanged".to_owned(),
            format!("schemas {FIRST} to {}", super::super::schema_version()),
            format!("Mash {VERSION}"),
            GUIDE.to_owned(),
        ] {
            assert!(message.contains(&expected), "{expected}: {message}");
        }
    }

    use crate::ErrorKind;
    use crate::history::{HistoryStore, tests::scratch::Scratch};

    /// The ledger as `SQLx` creates it, holding what a release through 0.4
    /// recorded for `versions`, and a table of the test's own beside it.
    async fn earlier_database(scratch: &Scratch, versions: &[i64]) {
        sqlx::raw_sql(
            "CREATE TABLE public._sqlx_migrations (
                 version bigint PRIMARY KEY,
                 description text NOT NULL,
                 installed_on timestamptz NOT NULL DEFAULT now(),
                 success boolean NOT NULL,
                 checksum bytea NOT NULL,
                 execution_time bigint NOT NULL
             );
             CREATE TABLE public.kept(id integer PRIMARY KEY,note text NOT NULL);
             INSERT INTO public.kept VALUES(1,'written before this release')",
        )
        .execute(&scratch.administrator)
        .await
        .unwrap();
        for version in versions {
            sqlx::query(
                "INSERT INTO public._sqlx_migrations(version,description,success,checksum,
                     execution_time) VALUES($1,'earlier',true,'\\x00'::bytea,1)",
            )
            .bind(version)
            .execute(&scratch.administrator)
            .await
            .unwrap();
        }
    }

    /// The test's own row, with the transaction that wrote it and where it lies.
    async fn kept(scratch: &Scratch) -> Vec<(i32, String, String, String)> {
        sqlx::query_as("SELECT id,note,xmin::text,ctid::text FROM public.kept")
            .fetch_all(&scratch.administrator)
            .await
            .unwrap()
    }

    fn urls() -> (String, String) {
        let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
        let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
        (url, admin)
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
    async fn postgres_history_earlier_database_is_refused_and_left_unchanged() {
        let (url, admin) = urls();
        // A database at the last earlier schema, one that stopped part way
        // there, and one whose ledger also holds this build's schema.
        for (versions, found) in [(&[22_i64][..], 22), (&[1, 2, 3], 3), (&[22, 23], 22)] {
            Scratch::run("mash_earlier", &url, &admin, async |scratch| {
                earlier_database(scratch, versions).await;
                let before = (scratch.snapshot().await, kept(scratch).await);
                assert_eq!(before.1.len(), 1);
                for _ in 0..2 {
                    let error = HistoryStore::open(&scratch.url).await.err().unwrap();
                    assert_eq!(error.error.kind, ErrorKind::SchemaIncompatible);
                    assert_eq!(error.error.message, earlier(found));
                    assert_eq!((scratch.snapshot().await, kept(scratch).await), before);
                }
                assert_eq!(
                    before.0["catalog"]["schemas"],
                    serde_json::json!(["public"]),
                    "{versions:?}"
                );
            })
            .await;
        }
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
    async fn postgres_history_opens_with_no_ledger_an_empty_one_or_only_this_builds_schemas() {
        let (url, admin) = urls();
        for ledger in [false, true] {
            Scratch::run("mash_current", &url, &admin, async |scratch| {
                if ledger {
                    earlier_database(scratch, &[]).await;
                } else {
                    sqlx::raw_sql(
                        "CREATE TABLE public.kept(id integer PRIMARY KEY,note text NOT NULL);
                         INSERT INTO public.kept VALUES(1,'written before this release')",
                    )
                    .execute(&scratch.administrator)
                    .await
                    .unwrap();
                }
                let before = kept(scratch).await;
                // The second start meets a ledger that holds only this build's schemas.
                for _ in 0..2 {
                    let store = HistoryStore::open(&scratch.url).await.unwrap();
                    let versions: Vec<i64> =
                        sqlx::query_scalar("SELECT version FROM public._sqlx_migrations")
                            .fetch_all(&store.pool)
                            .await
                            .unwrap();
                    let embedded: Vec<i64> = super::super::MIGRATIONS
                        .iter()
                        .map(|migration| migration.version)
                        .collect();
                    assert_eq!(versions, embedded, "ledger present: {ledger}");
                    store.pool.close().await;
                }
                assert_eq!(kept(scratch).await, before);
            })
            .await;
        }
    }
}

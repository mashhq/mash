//! Owned databases for tests. The configured database is only an administrative
//! entry point: test history is always written to a fresh, randomly named one.
use super::{HistoryStore, connection_options, database, token};
use crate::AppError;
use sqlx::{AssertSqlSafe, postgres::PgPoolOptions};
use std::{sync::Arc, time::Duration};

const LIMIT: Duration = Duration::from_secs(30);

/// A test's empty database, dropped after its last store or fixture owner.
/// Cleanup uses an independent runtime so panic unwinding and destruction of a
/// test's Tokio runtime cannot cancel it. A killed or non-unwinding process
/// still needs its test PostgreSQL container removed by the outer harness.
pub struct Database {
    name: String,
    url: String,
    admin: sqlx::postgres::PgConnectOptions,
    created: bool,
}

impl Database {
    /// Synchronous subprocess fixtures may be built inside a running Tokio
    /// test, so their short database setup uses a separate runtime thread.
    pub fn blocking_from_env() -> Arc<Self> {
        std::thread::spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(Self::from_env())
        })
        .join()
        .unwrap()
    }

    pub async fn from_env() -> Arc<Self> {
        let owner = std::env::var("MASH_TEST_POSTGRES_URL")
            .expect("set the disposable test PostgreSQL URL");
        let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| owner.clone());
        Self::create(&owner, &admin).await
    }

    pub async fn create(owner: &str, administrator: &str) -> Arc<Self> {
        let name = format!("mash_test_{}", &token().unwrap()[..24]);
        let mut url = reqwest::Url::parse(owner).unwrap();
        url.set_path(&name);
        let mut fixture = Arc::new(Self {
            name,
            url: url.into(),
            admin: connection_options(administrator).unwrap(),
            created: false,
        });
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(LIMIT)
            .connect_with(fixture.admin.clone())
            .await
            .unwrap();
        let role: String = sqlx::query_scalar("SELECT quote_ident($1)")
            .bind(connection_options(owner).unwrap().get_username())
            .fetch_one(&pool)
            .await
            .unwrap();
        tokio::time::timeout(
            LIMIT,
            sqlx::query(AssertSqlSafe(format!(
                "CREATE DATABASE {} OWNER {role} TEMPLATE template0",
                fixture.name
            )))
            .execute(&pool),
        )
        .await
        .expect("test database creation deadline")
        .expect("create fixture test database");
        // Only an acknowledged CREATE grants cleanup ownership. A refused or
        // ambiguous CREATE must never authorize dropping an existing name;
        // the outer disposable container also covers interrupted setup.
        Arc::get_mut(&mut fixture).unwrap().created = true;
        pool.close().await;
        fixture
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Point a separately configured login (notably the restricted reader) at
    /// this database without changing that login or any process environment.
    pub fn login_url(&self, login: &str) -> String {
        let mut url = reqwest::Url::parse(login).unwrap();
        url.set_path(&self.name);
        url.into()
    }

    pub async fn open(self: &Arc<Self>) -> Result<HistoryStore, AppError> {
        let mut store = HistoryStore::open(&self.url).await?;
        store.test_database = Some(self.clone());
        Ok(store)
    }

    pub async fn open_with_analytics(self: &Arc<Self>) -> Result<HistoryStore, AppError> {
        let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL")
            .expect("set the disposable test analytical reader URL");
        let mut store =
            HistoryStore::open_with_analytics(&self.url, &self.login_url(&reader)).await?;
        store.test_database = Some(self.clone());
        Ok(store)
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        if !self.created {
            return;
        }
        let admin = self.admin.clone();
        let name = self.name.clone();
        let outcome = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    tokio::time::timeout(LIMIT, async {
                        let pool = PgPoolOptions::new()
                            .max_connections(1)
                            .acquire_timeout(LIMIT)
                            .connect_with(admin)
                            .await
                            .map_err(database)?;
                        let result = sqlx::query(AssertSqlSafe(format!(
                            "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
                        )))
                        .execute(&pool)
                        .await
                        .map_err(database);
                        pool.close().await;
                        result.map(|_| ())
                    })
                    .await
                    .expect("test database cleanup deadline")
                })
        })
        .join();
        if !matches!(outcome, Ok(Ok(()))) {
            eprintln!("failed to remove fixture test database {}", self.name);
            assert!(std::thread::panicking(), "test database cleanup failed");
        }
    }
}

impl HistoryStore {
    pub async fn for_test() -> Result<Self, AppError> {
        Database::from_env().await.open().await
    }

    pub async fn for_test_with_analytics() -> Result<Self, AppError> {
        Database::from_env().await.open_with_analytics().await
    }

    /// Reopen the same test history rather than creating another database.
    pub async fn reopen_for_test(&self) -> Result<Self, AppError> {
        self.test_database
            .as_ref()
            .expect("fixture test database")
            .open()
            .await
    }

    pub fn test_database_url(&self) -> &str {
        self.test_database
            .as_ref()
            .expect("fixture test database")
            .url()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn exists(name: &str) -> bool {
        let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL")
            .or_else(|_| std::env::var("MASH_TEST_POSTGRES_URL"))
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .connect_with(connection_options(&admin).unwrap())
            .await
            .unwrap();
        let found = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_database WHERE datname=$1)")
            .bind(name)
            .fetch_one(&pool)
            .await
            .unwrap();
        pool.close().await;
        found
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL with CREATEDB"]
    async fn postgres_test_databases_isolate_history_and_clean_after_last_owner() {
        let first = Database::from_env().await;
        let second = Database::from_env().await;
        assert_ne!(first.name, second.name);
        let first_store = first.open().await.unwrap();
        let second_store = second.open().await.unwrap();
        let identity = crate::history::node_identity("same-group", "same-node");
        first_store.admit(&identity).await.unwrap();
        let first_count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.machines")
            .fetch_one(&first_store.pool)
            .await
            .unwrap();
        let second_count: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.machines")
            .fetch_one(&second_store.pool)
            .await
            .unwrap();
        assert_eq!((first_count, second_count), (1, 0));
        let first_name = first.name.clone();
        drop(first);
        let reopened = first_store.reopen_for_test().await.unwrap();
        drop(first_store);
        assert!(exists(&first_name).await);
        drop(reopened);
        assert!(!exists(&first_name).await);
        let second_name = second.name.clone();
        drop(second_store);
        drop(second);
        assert!(!exists(&second_name).await);
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL with CREATEDB and LLVM panic unwinding"]
    async fn postgres_test_database_is_removed_when_a_test_panics() {
        let database = Database::from_env().await;
        let name = database.name.clone();
        let task = tokio::spawn(async move {
            let _store = database.open().await.unwrap();
            panic!("deliberate fixture unwind");
        });
        assert!(task.await.unwrap_err().is_panic());
        assert!(!exists(&name).await);
    }

    #[test]
    #[ignore = "requires disposable PostgreSQL with CREATEDB"]
    fn postgres_test_database_is_removed_with_background_tasks_at_runtime_teardown() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let name = runtime.block_on(async {
            let database = Database::from_env().await;
            let name = database.name.clone();
            let store = database.open().await.unwrap();
            tokio::spawn(async move {
                std::future::pending::<()>().await;
                drop(store);
            });
            name
        });
        drop(runtime);
        let verification = tokio::runtime::Runtime::new().unwrap();
        assert!(!verification.block_on(exists(&name)));
    }
}

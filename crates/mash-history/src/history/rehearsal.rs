//! Run startup migrations on an operator-created disposable clone.
//! Creating and removing the clone belongs to deployment tooling.
use super::{AppError, DatabasePreflight, HistoryStore, connection_options, preflight_database};

fn disposable_name(name: &str) -> bool {
    name.strip_prefix("mash_deploy_rehearsal_")
        .is_some_and(|suffix| {
            suffix.len() == 24 && suffix.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// Exercise startup against a fresh clone made by deployment tooling.
/// Check the reserved database name before connecting. This operation mutates
/// the clone; it must never be given the serving database's address.
pub async fn rehearse_database(url: &str) -> Result<DatabasePreflight, AppError> {
    let options = connection_options(url)?;
    if !options.get_database().is_some_and(disposable_name) {
        return Err(AppError::configuration(
            "migration rehearsal requires a disposable database named mash_deploy_rehearsal_ followed by 24 hexadecimal characters",
        ));
    }
    preflight_database(url).await?;
    let store = HistoryStore::open(url).await?;
    store.pool.close().await;
    preflight_database(url).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preflight_rehearsal_requires_an_owned_clone_name() {
        assert!(disposable_name(
            "mash_deploy_rehearsal_0123456789abcdef01234567"
        ));
        for name in [
            "mash",
            "postgres",
            "mash_deploy_rehearsal_",
            "mash_deploy_rehearsal_0123456789abcdef0123456g",
        ] {
            assert!(!disposable_name(name));
        }
    }

    #[tokio::test]
    async fn preflight_rehearsal_refuses_a_serving_database_before_connecting() {
        let error = rehearse_database("postgresql://test@127.0.0.1:1/mash")
            .await
            .unwrap_err();
        assert!(error.error.message.contains("disposable database"));
    }

    #[tokio::test]
    #[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
    async fn postgres_preflight_rehearsal_applies_pending_migrations_on_a_clone() {
        use crate::history::{MIGRATIONS, tests::scratch::Scratch};
        let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
        let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
        Scratch::run("mash_deploy_rehearsal", &url, &admin, async |scratch| {
            let earlier = sqlx::migrate::Migrator::with_migrations(
                MIGRATIONS
                    .iter()
                    .filter(|migration| migration.version < super::super::schema_version())
                    .cloned()
                    .collect(),
            );
            super::super::migrate(&scratch.administrator, &earlier)
                .await
                .unwrap();
            assert_eq!(
                preflight_database(&scratch.url)
                    .await
                    .unwrap()
                    .pending_migrations,
                [super::super::schema_version()]
            );
            let report = rehearse_database(&scratch.url).await.unwrap();
            assert_eq!(report.pending_migrations, [] as [i64; 0]);
            assert_eq!(
                report.installed_schema,
                Some(super::super::schema_version())
            );
        })
        .await;
    }
}

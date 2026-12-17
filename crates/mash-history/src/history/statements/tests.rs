use super::super::tests::scratch::Scratch;
use super::*;
use crate::history::analytics::tests::fixture;

fn url() -> String {
    std::env::var("MASH_TEST_POSTGRES_URL").unwrap()
}

fn code(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .map(std::borrow::Cow::into_owned)
}

async fn listed(store: &HistoryStore, marker: &str) -> Vec<Statement> {
    top_statements(store.test_database_url(), TOP_LIMIT)
        .await
        .unwrap()
        .statements
        .into_iter()
        .filter(|statement| statement.query.contains(marker))
        .collect()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_statement_statistics_hide_literals_from_the_reader_and_reset_on_clearing() {
    let (store, identity) = fixture().await;
    let mut connection = store.pool.acquire().await.unwrap();
    if kept(&mut connection).await.unwrap().is_none() {
        // A PostgreSQL that does not preload the module keeps nothing, and
        // the report says how to make it.
        let report = top_statements(store.test_database_url(), 5).await.unwrap();
        assert!(!report.kept && report.next.is_some());
        store.clear_usage(&identity.group_id).await.unwrap();
        return;
    }
    let marker = format!("mash_marker_{}", &crate::history::token().unwrap()[..12]);
    for _ in 0..TOP_LIMIT {
        sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(format!(
            "SELECT 'a-literal-of-history'::text AS {marker}"
        )))
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    }
    drop(connection);
    let found = listed(&store, &marker).await;
    assert_eq!(found.len(), 1);
    assert!(found[0].calls >= TOP_LIMIT);
    // PostgreSQL keeps the statement with its constants replaced.
    assert!(!found[0].query.contains("a-literal-of-history"));
    assert!(found[0].query.contains("$1"));

    // The reader can reach neither the statistics nor their schema.
    let reader = store.analytics_pool.as_ref().unwrap();
    for statement in [
        "SELECT count(*) FROM mash_diagnostics.pg_stat_statements",
        "SELECT count(*) FROM mash_diagnostics.pg_stat_statements(true)",
        "SELECT mash_diagnostics.pg_stat_statements_reset()",
    ] {
        let error = sqlx::query(statement).execute(reader).await.unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("42501"), "{statement}");
    }
    let readable: bool = sqlx::query_scalar(
        "SELECT pg_has_role('mash_analytics_reader','pg_read_all_stats','USAGE')",
    )
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert!(!readable);

    store.clear_usage(&identity.group_id).await.unwrap();
    assert!(listed(&store, &marker).await.is_empty());
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL preloading pg_stat_statements"]
async fn postgres_statement_statistics_clear_only_their_own_database() {
    let (first, identity) = fixture().await;
    let (second, other) = fixture().await;
    let mut connection = first.pool.acquire().await.unwrap();
    assert!(
        kept(&mut connection).await.unwrap().is_some(),
        "preload pg_stat_statements"
    );
    drop(connection);
    let marker = format!("mash_marker_{}", &crate::history::token().unwrap()[..12]);
    for store in [&first, &second] {
        for _ in 0..TOP_LIMIT {
            sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(format!(
                "SELECT 'fixture-history'::text AS {marker}"
            )))
            .fetch_one(&store.pool)
            .await
            .unwrap();
        }
    }
    let before = listed(&second, &marker).await;
    let since = top_statements(second.test_database_url(), TOP_LIMIT)
        .await
        .unwrap()
        .since;
    assert!(since.is_some());
    let first_since = top_statements(first.test_database_url(), TOP_LIMIT)
        .await
        .unwrap()
        .since;
    assert!(first_since.is_some());
    assert_eq!(before.len(), 1);
    assert_eq!(listed(&first, &marker).await[0].calls, before[0].calls);
    first.clear_usage(&identity.group_id).await.unwrap();
    assert!(listed(&first, &marker).await.is_empty());
    assert_ne!(
        top_statements(first.test_database_url(), TOP_LIMIT)
            .await
            .unwrap()
            .since,
        first_since
    );
    assert_eq!(listed(&second, &marker).await[0].calls, before[0].calls);
    assert_eq!(
        top_statements(second.test_database_url(), TOP_LIMIT)
            .await
            .unwrap()
            .since,
        since
    );
    sqlx::query_scalar::<_, String>(sqlx::AssertSqlSafe(format!(
        "SELECT 'fixture-history'::text AS {marker}"
    )))
    .fetch_one(&first.pool)
    .await
    .unwrap();
    assert_eq!(listed(&first, &marker).await[0].calls, 1);
    first.forget(&identity, "chat").await.unwrap();
    assert!(listed(&first, &marker).await.is_empty());
    assert_eq!(listed(&second, &marker).await[0].calls, before[0].calls);
    assert_eq!(
        top_statements(second.test_database_url(), TOP_LIMIT)
            .await
            .unwrap()
            .since,
        since
    );
    second.clear_usage(&other.group_id).await.unwrap();
    assert!(listed(&second, &marker).await.is_empty());
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL with CREATEDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_slow_analytical_plans_are_explained_only_while_configured() {
    let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url());
    Scratch::run("mash_explain", &url(), &admin, async |scratch| {
        let mut reader = reqwest::Url::parse(
            &std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap(),
        )
        .unwrap();
        reader.set_path(&scratch.name);
        let settings = async |store: &HistoryStore| -> Vec<String> {
            sqlx::query_scalar(
                "SELECT setting FROM pg_db_role_setting s CROSS JOIN LATERAL unnest(s.setconfig) setting
                 WHERE s.setrole='mash_analytics_reader'::regrole
                   AND s.setdatabase=(SELECT oid FROM pg_database WHERE datname=current_database())
                 ORDER BY 1",
            )
            .fetch_all(&store.pool)
            .await
            .unwrap()
        };
        let store = HistoryStore::open_for_service(&scratch.url, reader.as_str(), Some(5000))
            .await
            .unwrap();
        assert_eq!(settings(&store).await, explained(Some(5000)));
        // The reader's own sessions load the module with those settings.
        let pool = store.analytics_pool.as_ref().unwrap();
        let shown: (String, String, String) = sqlx::query_as(
            "SELECT current_setting('auto_explain.log_min_duration'),current_setting('auto_explain.log_analyze'),current_setting('auto_explain.log_parameter_max_length')",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        assert_eq!(shown, ("5s".into(), "off".into(), "0".into()));
        // Opening again as configured changes nothing; without the setting
        // the reader's settings are gone.
        explain_analytics(&store.pool, Some(5000)).await.unwrap();
        assert_eq!(settings(&store).await, explained(Some(5000)));
        explain_analytics(&store.pool, None).await.unwrap();
        assert_eq!(settings(&store).await, Vec::<String>::new());
        store.pool.close().await;
        pool.close().await;
    })
    .await;
}

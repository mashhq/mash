use super::tests::fixture;
use crate::history::HistoryStore;
use sqlx::{AssertSqlSafe, PgConnection};

async fn count(connection: &mut PgConnection) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM mash_analytics_v1.chats")
        .fetch_one(connection)
        .await
        .unwrap()
}

async fn assert_forbidden_sql(store: &HistoryStore, group: &str, nodes: &[String]) {
    for sql in [
        "SELECT content FROM mash.messages",
        "SELECT * FROM mash.message_analytics",
        "SELECT * FROM mash.authorized_message_analytics",
        "SELECT * FROM mash.message_payloads",
        "SELECT * FROM mash.message_payload_values",
        "SELECT * FROM mash.analytics_context",
        "SELECT * FROM mash.analytics_identity",
        "UPDATE mash.analytics_context SET nodes=ARRAY['analytics']",
        "CREATE FUNCTION mash_analytics_v1.escape() RETURNS text LANGUAGE sql AS 'SELECT current_user::text'",
    ] {
        let mut session = store.analytics_session(group, nodes, 10_000).await.unwrap();
        assert!(
            sqlx::query(AssertSqlSafe(sql))
                .execute(session.connection())
                .await
                .is_err(),
            "restricted reader accepted {sql}"
        );
        session.finish().await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_database_privileges_enforce_scope_without_query_guard() {
    let (store, identity) = fixture().await;
    let (other, other_identity) = super::tests::fixture_in(store.clone()).await;
    let another_node = crate::shared::server::Identity {
        node_id: "another-machine".into(),
        ..identity.clone()
    };
    store.admit(&another_node).await.unwrap();
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let messages = store.chat_messages(&identity, "chat").await.unwrap();
    let mut transaction = store.write(&another_node).await.unwrap();
    crate::history::replace_chat(&mut transaction, &another_node, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let allowed = [identity.node_id.clone()];
    let owner: String = sqlx::query_scalar("SELECT current_user::text")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    let mut session = store
        .analytics_session(&identity.group_id, &allowed, 10_000)
        .await
        .unwrap();
    assert_eq!(count(session.connection()).await, 1);
    sqlx::query("SELECT set_config('mash.group_id',$1,true),set_config('mash.nodes','{}',true)")
        .bind(&other_identity.group_id)
        .execute(session.connection())
        .await
        .unwrap();
    assert_eq!(count(session.connection()).await, 1);
    let visible: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT group_id||'/'||node_id FROM mash_analytics_v1.message_analytics",
    )
    .fetch_all(session.connection())
    .await
    .unwrap();
    assert_eq!(
        visible,
        vec![format!("{}/{}", identity.group_id, identity.node_id)]
    );
    session.finish().await.unwrap();
    let mut session = store
        .analytics_session(
            &identity.group_id,
            &[identity.node_id.clone(), another_node.node_id.clone()],
            10_000,
        )
        .await
        .unwrap();
    assert_eq!(count(session.connection()).await, 2);
    session.finish().await.unwrap();

    assert_forbidden_sql(&store, &identity.group_id, &allowed).await;
    let mut session = store
        .analytics_session(&identity.group_id, &allowed, 10_000)
        .await
        .unwrap();
    assert!(
        sqlx::query("SELECT set_config('role',$1,true)")
            .bind(owner)
            .execute(session.connection())
            .await
            .is_err()
    );
    session.finish().await.unwrap();
    let pool = store.analytics_pool.as_ref().unwrap();
    let mut connection = pool.acquire().await.unwrap();
    assert_eq!(count(&mut connection).await, 0);
    drop(connection);
    let mut session = store
        .analytics_session(&identity.group_id, &[], 10_000)
        .await
        .unwrap();
    assert_eq!(count(session.connection()).await, 0);
    session.finish().await.unwrap();
    store.retire(&identity).await.unwrap();
    store.retire(&another_node).await.unwrap();
    other.retire(&other_identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_authorization_expires_at_transaction_and_cancellation_boundaries() {
    let (store, identity) = fixture().await;
    let allowed = [identity.node_id.clone()];
    let mut session = store
        .analytics_session(&identity.group_id, &allowed, 10_000)
        .await
        .unwrap();
    assert_eq!(count(session.connection()).await, 1);
    sqlx::query("ROLLBACK")
        .execute(session.connection())
        .await
        .unwrap();
    sqlx::query("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(session.connection())
        .await
        .unwrap();
    assert_eq!(count(session.connection()).await, 0);
    session.finish().await.unwrap();

    let mut session = store
        .analytics_session(&identity.group_id, &allowed, 100)
        .await
        .unwrap();
    // The same SQLx prepared statement must recheck authorization each time.
    assert_eq!(count(session.connection()).await, 1);
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert_eq!(count(session.connection()).await, 0);
    session.finish().await.unwrap();

    let mut session = store
        .analytics_session(&identity.group_id, &allowed, 10_000)
        .await
        .unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(session.connection())
        .await
        .unwrap();
    drop(session);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM mash.analytics_context WHERE backend_pid=$1)",
            )
            .bind(pid)
            .fetch_one(&store.pool)
            .await
            .unwrap();
            if !exists {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let mut session = store
        .analytics_session("another-group", &allowed, 10_000)
        .await
        .unwrap();
    assert_eq!(count(session.connection()).await, 0);
    session.finish().await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_statement_admitted_before_expiry_remains_time_bounded() {
    let (store, identity) = fixture().await;
    let mut session = store
        .analytics_session(
            &identity.group_id,
            std::slice::from_ref(&identity.node_id),
            200,
        )
        .await
        .unwrap();
    assert_eq!(count(session.connection()).await, 1);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let started = std::time::Instant::now();
    let error = sqlx::query("SELECT pg_sleep(2) FROM mash_analytics_v1.chats")
        .execute(session.connection())
        .await
        .unwrap_err();
    assert_eq!(
        error.as_database_error().unwrap().code().as_deref(),
        Some("57014")
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    session.finish().await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_rejects_owner_login_and_missing_reader_configuration() {
    let database = crate::history::testing::Database::from_env().await;
    let url = database.url().to_owned();
    assert!(HistoryStore::open_with_analytics(&url, &url).await.is_err());
    let store = database.open().await.unwrap();
    assert!(store.analytics_session("group", &[], 1000).await.is_err());
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_concurrent_sessions_keep_independent_authorization() {
    let (store, identity) = fixture().await;
    let (other, other_identity) = super::tests::fixture_in(store.clone()).await;
    let nodes = [identity.node_id.clone()];
    let (mut first, mut second) = tokio::try_join!(
        store.analytics_session(&identity.group_id, &nodes, 10_000),
        store.analytics_session(&other_identity.group_id, &nodes, 10_000),
    )
    .unwrap();
    for (session, group) in [
        (&mut first, &identity.group_id),
        (&mut second, &other_identity.group_id),
    ] {
        let visible: Vec<String> =
            sqlx::query_scalar("SELECT group_id FROM mash_analytics_v1.chats")
                .fetch_all(session.connection())
                .await
                .unwrap();
        assert_eq!(visible, vec![group.clone()]);
    }
    first.finish().await.unwrap();
    assert_eq!(count(second.connection()).await, 1);
    second.finish().await.unwrap();
    store.retire(&identity).await.unwrap();
    other.retire(&other_identity).await.unwrap();
}

/// The reader login opens against a new schema, and any grant beyond its
/// contract stops the start with the remedy.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL admin, owner and restricted analytics reader URLs"]
async fn postgres_analytics_reader_with_a_grant_beyond_its_contract_is_refused_with_the_remedy() {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap_or_else(|_| url.clone());
    crate::history::tests::scratch::Scratch::run("mash_reader", &url, &admin, async |scratch| {
        let reader_url = scratch.reader_url();
        for (change, restore) in [
            ("SELECT 1", "SELECT 1"),
            (
                "GRANT USAGE ON SCHEMA mash TO mash_analytics_reader",
                "REVOKE USAGE ON SCHEMA mash FROM mash_analytics_reader",
            ),
            (
                "GRANT CREATE ON SCHEMA mash_analytics_v1 TO mash_analytics_reader",
                "REVOKE CREATE ON SCHEMA mash_analytics_v1 FROM mash_analytics_reader",
            ),
        ] {
            // The first round only creates the schema the grants name.
            let history = HistoryStore::open_with_analytics(&scratch.url, &reader_url)
                .await
                .unwrap();
            history.analytics_pool.as_ref().unwrap().close().await;
            history.pool.close().await;
            sqlx::query(change)
                .execute(&scratch.administrator)
                .await
                .unwrap();
            let outcome = HistoryStore::open_with_analytics(&scratch.url, &reader_url).await;
            if change == restore {
                let history = outcome.unwrap();
                history.analytics_pool.as_ref().unwrap().close().await;
                history.pool.close().await;
            } else {
                let error = outcome.err().unwrap();
                assert!(
                    error.error.message.contains("restricted reader contract")
                        && error
                            .error
                            .message
                            .contains("deployment/compose/postgres-init.sh"),
                    "{error:?}"
                );
            }
            sqlx::query(restore)
                .execute(&scratch.administrator)
                .await
                .unwrap();
        }
    })
    .await;
}

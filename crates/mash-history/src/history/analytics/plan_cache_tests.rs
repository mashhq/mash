use super::tests::fixture;
use crate::shared::server::Identity;
use sqlx::{AssertSqlSafe, types::Json};

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_prepared_queries_keep_custom_plans_across_scopes() {
    let (store, identity) = fixture().await;
    let other = Identity {
        node_id: "second-machine".into(),
        ..identity.clone()
    };
    store.admit(&other).await.unwrap();
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    for message in &mut messages {
        message.created_at = message.created_at.map(|timestamp| timestamp + 10_000);
    }
    let mut transaction = store.write(&other).await.unwrap();
    crate::history::replace_chat(&mut transaction, &other, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();

    // Reserve one of the two pool connections so every request reuses the
    // same physical reader and its SQLx prepared-statement cache.
    let pool = store.analytics_pool.as_ref().unwrap();
    let reserved = pool.acquire().await.unwrap();
    let statement = format!(
        "{} SELECT count(*) FROM mash_query_data_messages /* scope_cache_regression */",
        super::SCOPE
    );
    let mut expected_pid = None;
    for (node, start, expected) in [
        (&identity.node_id, 0, 2),
        (&other.node_id, 0, 2),
        (&identity.node_id, 1500, 1),
        (&other.node_id, 11_500, 1),
        (&identity.node_id, 3000, 0),
        (&other.node_id, 13_000, 0),
        (&identity.node_id, 0, 2),
        (&other.node_id, 0, 2),
    ] {
        let mut session = store
            .analytics_session(&identity.group_id, std::slice::from_ref(node), 10_000)
            .await
            .unwrap();
        let (pid, mode, isolation, read_only): (i32, String, String, String) = sqlx::query_as(
            "SELECT pg_backend_pid(),current_setting('plan_cache_mode'),current_setting('transaction_isolation'),current_setting('transaction_read_only')",
        )
        .fetch_one(session.connection())
        .await
        .unwrap();
        assert_eq!(*expected_pid.get_or_insert(pid), pid);
        assert_eq!(mode, "force_custom_plan");
        assert_eq!(isolation, "repeatable read");
        assert_eq!(read_only, "on");
        // The text requests both machines. The protected session still admits
        // only its current machine, including after six cached executions.
        let context = serde_json::json!({
            "nodes": [&identity.node_id, &other.node_id],
            "selection": {"start": start}
        });
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(statement.as_str()))
            .bind(&identity.group_id)
            .bind(Json(context))
            .fetch_one(session.connection())
            .await
            .unwrap();
        assert_eq!(count, expected);
        session.finish().await.unwrap();
    }
    let mut connection = pool.acquire().await.unwrap();
    let (mode, custom, generic): (String, i64, i64) = sqlx::query_as(
        "SELECT current_setting('plan_cache_mode'),custom_plans,generic_plans FROM pg_prepared_statements WHERE statement LIKE '%/* scope_cache_regression */'",
    )
    .fetch_one(&mut *connection)
    .await
    .unwrap();
    assert_eq!(mode, "auto");
    assert_eq!(custom, 8);
    assert_eq!(generic, 0);
    let unauthorized: i64 = sqlx::query_scalar("SELECT count(*) FROM mash_analytics_v1.messages")
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    assert_eq!(unauthorized, 0);
    drop(connection);
    drop(reserved);
    store.retire(&identity).await.unwrap();
    store.retire(&other).await.unwrap();
}

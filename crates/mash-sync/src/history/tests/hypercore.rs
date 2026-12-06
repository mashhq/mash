use super::{chat, message};
use crate::{
    history::{HistoryStore, replace_chat, token, writing},
    role::Role,
    shared::{protocol::MessageRecord, server::Identity},
};
use sqlx::PgConnection;

pub(in crate::history) async fn assert_projection(store: &HistoryStore, identity: &Identity) {
    let differences: i64 = sqlx::query_scalar(
        "WITH canonical AS (
             SELECT to_jsonb(m) AS row FROM mash.messages m WHERE group_id=$1 AND node_id=$2
         ), projected AS (
             SELECT to_jsonb(m)-'partition_key' AS row FROM mash.message_analytics m
             WHERE group_id=$1 AND node_id=$2
         ) SELECT count(*) FROM (
             (SELECT * FROM canonical EXCEPT ALL SELECT * FROM projected)
             UNION ALL (SELECT * FROM projected EXCEPT ALL SELECT * FROM canonical)
         ) difference",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(differences, 0);
}

async fn replace(store: &HistoryStore, identity: &Identity, messages: &[MessageRecord]) {
    let mut transaction = store.write(identity).await.unwrap();
    replace_chat(&mut transaction, identity, &chat(), messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    assert_projection(store, identity).await;
}

async fn assert_messages(store: &HistoryStore, identity: &Identity, expected: &[MessageRecord]) {
    let actual = store.chat_messages(identity, "chat").await.unwrap();
    assert_eq!(
        serde_json::to_value(actual).unwrap(),
        serde_json::to_value(expected).unwrap()
    );
}

pub(in crate::history) async fn compress(connection: &mut PgConnection, identity: &Identity) {
    let chunks: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT tableoid::regclass::text FROM mash.message_analytics
         WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&mut *connection)
    .await
    .unwrap();
    for chunk in chunks {
        sqlx::query("CALL public.convert_to_columnstore($1::regclass, if_not_columnstore=>true)")
            .bind(chunk)
            .execute(&mut *connection)
            .await
            .unwrap();
    }
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_hypercore_replacement_correction_forget_and_retire_are_atomic() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "node".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let peer = Identity {
        node_id: "peer".into(),
        ..identity.clone()
    };
    let foreign = Identity {
        group_id: token().unwrap(),
        ..identity.clone()
    };
    let original = [
        message("prompt", 0, Role::User),
        message("answer", 1, Role::Assistant),
    ];
    for target in [&identity, &peer, &foreign] {
        store.admit(target).await.unwrap();
        replace(&store, target, &original).await;
    }
    let mut connection = store.pool.acquire().await.unwrap();
    compress(&mut connection, &identity).await;
    drop(connection);
    let mut changed = original.to_vec();
    changed[0].created_at = None;
    changed[0].projection = "corrected dialogue".into();
    changed[1].created_at = Some(-604_800_001);
    changed.push(message("append", 2, Role::User));
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat(), &changed)
        .await
        .unwrap();
    assert_messages(&store, &identity, &original).await;
    transaction.rollback().await.unwrap();
    assert_projection(&store, &identity).await;
    replace(&store, &identity, &changed).await;
    assert_messages(&store, &identity, &changed).await;
    replace(&store, &identity, &changed[..1]).await;
    store.forget(&identity, "chat").await.unwrap();
    assert_projection(&store, &identity).await;
    replace(&store, &identity, &original).await;
    assert_eq!(store.counts(&identity).await.unwrap().messages, 0);
    for target in [&peer, &foreign] {
        assert_messages(&store, target, &original).await;
        assert_projection(&store, target).await;
    }
    for target in [&identity, &peer, &foreign] {
        store.retire(target).await.unwrap();
        assert_projection(&store, target).await;
    }
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_hypercore_ingest_preserves_signed_milliseconds_and_compressed_cascades() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "boundaries".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let times = [
        None,
        Some(i64::MIN),
        Some(i64::MIN + 1),
        Some(-1),
        Some(0),
        Some(i64::MAX - 1),
        Some(i64::MAX),
    ];
    let messages: Vec<_> = times
        .into_iter()
        .enumerate()
        .map(|(index, created_at)| {
            let mut row = message(
                &format!("message-{index}"),
                i64::try_from(index).unwrap(),
                Role::User,
            );
            row.created_at = created_at;
            row
        })
        .collect();
    replace(&store, &identity, &messages).await;
    let mut connection = store.pool.acquire().await.unwrap();
    compress(&mut connection, &identity).await;
    drop(connection);
    assert_projection(&store, &identity).await;
    store.retire(&identity).await.unwrap();
    assert_projection(&store, &identity).await;
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_hypercore_failure_between_canonical_and_projection_rolls_back() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "rollback".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let original = [message("retained", 0, Role::User)];
    replace(&store, &identity, &original).await;
    let mut transaction = store.write(&identity).await.unwrap();
    let chat = chat();
    writing::begin_chat(&mut transaction, &identity, &chat)
        .await
        .unwrap();
    writing::write_message(
        &mut transaction,
        &identity,
        &chat,
        &message("new", 0, Role::User),
    )
    .await
    .unwrap();
    // The test transaction creates a duplicate only in the derived relation.
    // finish_chat must fail at its real insert and the outer rollback must
    // restore both the canonical history and the prior projection.
    sqlx::query(include_str!("../writing_analytics.sql"))
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat.id)
        .execute(&mut *transaction)
        .await
        .unwrap();
    let error = writing::finish_chat(&mut transaction, &identity, &chat, "fixture")
        .await
        .unwrap_err();
    assert!(error.error.message.contains("23505"));
    transaction.rollback().await.unwrap();
    assert_messages(&store, &identity, &original).await;
    assert_projection(&store, &identity).await;
    store.retire(&identity).await.unwrap();
}

#[test]
fn hypercore_projection_routes_only_candidate_scans() {
    let scope = include_str!("../analytics/scope.sql");
    assert_eq!(
        scope
            .matches("FROM mash_analytics_v1.message_analytics m")
            .count(),
        1
    );
    assert_eq!(
        scope.matches("FROM mash_analytics_v1.messages m").count(),
        2
    );
    let migration = include_str!("../../../migrations/18_message_analytics.sql");
    assert!(migration.contains("ON DELETE CASCADE"));
    assert!(migration.contains("604800000::bigint"));
    assert!(!include_str!("../writing_analytics.sql").contains("to_timestamp"));
}

#[tokio::test]
#[ignore = "requires disposable TimescaleDB via MASH_TEST_POSTGRES_URL"]
async fn postgres_hypercore_native_policy_converts_eligible_integer_chunks() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "policy".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let now: i64 = sqlx::query_scalar("SELECT mash.analytics_now()")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    let mut old = message("old", 0, Role::User);
    old.created_at = Some(now - 14 * 86_400_000);
    let mut recent = message("recent", 1, Role::User);
    recent.created_at = Some(now);
    replace(&store, &identity, &[old, recent]).await;
    let policy: i32 = sqlx::query_scalar(
        "SELECT job_id FROM timescaledb_information.jobs
         WHERE hypertable_schema='mash' AND hypertable_name='message_analytics'
         AND proc_name='policy_compression'",
    )
    .fetch_one(&store.pool)
    .await
    .unwrap();
    sqlx::query("CALL public.run_job($1)")
        .bind(policy)
        .execute(&store.pool)
        .await
        .unwrap();
    let rows: Vec<(String, bool)> = sqlx::query_as(
        "SELECT m.id,c.is_compressed FROM mash.message_analytics m
         JOIN timescaledb_information.chunks c
         ON m.tableoid=format('%I.%I',c.chunk_schema,c.chunk_name)::regclass
         WHERE m.group_id=$1 AND m.node_id=$2 ORDER BY m.id",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    assert_eq!(rows, vec![("old".into(), true), ("recent".into(), false)]);
    assert_projection(&store, &identity).await;
    store.retire(&identity).await.unwrap();
}

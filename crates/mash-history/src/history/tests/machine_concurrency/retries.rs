use super::*;
use sqlx::AssertSqlSafe;

pub(super) async fn assert_retry_boundaries(store: &HistoryStore) {
    sqlx::raw_sql(
        "DROP TRIGGER test_commit_gate ON mash.chats;
         DROP FUNCTION mash.test_commit_gate();
         CREATE SEQUENCE mash.test_retry_attempts",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    for (index, (state, deferred, attempts)) in [
        ("40P01", false, 8),
        ("40001", false, 1),
        ("08006", false, 1),
        ("40P01", true, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let identity = Identity {
            group_id: "commit-race".into(),
            node_id: format!("retry-boundary-{index}"),
            generation: String::new(),
            dimensions: 384,
        };
        store.admit(&identity).await.unwrap();
        let commit = stage(store, &identity).await;
        install_abort(&store.pool, state, deferred).await;
        let error = store.ingest(&identity, &commit).await.unwrap_err();
        assert!(error.error.message.contains(state), "{error:?}");
        assert_eq!(
            error.transaction_abort(),
            (state == "40P01").then_some(mash_model::TransactionAbort::Deadlock)
        );
        if state == "40P01" {
            let phase = if deferred {
                "commit"
            } else {
                "command acceptance"
            };
            assert!(error.error.message.contains(&format!(
                "during ingestion {phase} (transaction attempt {attempts})"
            )));
        }
        let observed: i64 = sqlx::query_scalar("SELECT last_value FROM mash.test_retry_attempts")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(observed, attempts, "SQLSTATE {state}, deferred={deferred}");
        assert_rollback(store, &identity).await;
        sqlx::query("DROP TRIGGER test_retry_abort ON mash.chats")
            .execute(&store.pool)
            .await
            .unwrap();
        let receipt = store.ingest(&identity, &commit).await.unwrap();
        assert_eq!(receipt.history_revision, 1);
        assert_eq!(store.ingest(&identity, &commit).await.unwrap(), receipt);
        super::super::message_analytics::assert_projection(store, &identity).await;
    }
    last_attempt_recovers(store).await;
}

async fn last_attempt_recovers(store: &HistoryStore) {
    let identity = Identity {
        group_id: "commit-race".into(),
        node_id: "last-attempt".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let command = stage(store, &identity).await;
    install_abort(&store.pool, "40P01", false).await;
    sqlx::raw_sql(
        "CREATE OR REPLACE FUNCTION mash.test_retry_abort() RETURNS trigger
         LANGUAGE plpgsql AS $$
         DECLARE
           attempt bigint := nextval('mash.test_retry_attempts');
           -- A replay runs alone among chat writers; a first attempt does not.
           serialized boolean := EXISTS (
             SELECT 1 FROM pg_locks WHERE pid=pg_backend_pid() AND granted
               AND relation='mash.chats'::regclass AND mode='ShareRowExclusiveLock');
         BEGIN
           IF serialized <> (attempt > 1) THEN
             RAISE EXCEPTION 'attempt % serialized chat writers: %', attempt, serialized;
           END IF;
           IF attempt <= 7 THEN
             RAISE EXCEPTION 'injected native transaction failure' USING ERRCODE='40P01';
           END IF;
           RETURN NEW;
         END $$",
    )
    .execute(&store.pool)
    .await
    .unwrap();
    let receipt = store.ingest(&identity, &command).await.unwrap();
    assert_eq!(receipt.history_revision, 1);
    assert_eq!(store.ingest(&identity, &command).await.unwrap(), receipt);
    let attempts: i64 = sqlx::query_scalar("SELECT last_value FROM mash.test_retry_attempts")
        .fetch_one(&store.pool)
        .await
        .unwrap();
    assert_eq!(attempts, 8);
    assert_eq!(
        store.chat_messages(&identity, "chat").await.unwrap().len(),
        1
    );
    super::super::message_analytics::assert_projection(store, &identity).await;
}

async fn install_abort(pool: &PgPool, state: &str, deferred: bool) {
    // Test-owned identifiers and a fixed SQLSTATE matrix. The sequence survives
    // rollback, so it independently counts actual transaction attempts.
    sqlx::raw_sql(AssertSqlSafe(format!(
        "ALTER SEQUENCE mash.test_retry_attempts RESTART WITH 1;
         CREATE OR REPLACE FUNCTION mash.test_retry_abort() RETURNS trigger
         LANGUAGE plpgsql AS $$ BEGIN
           PERFORM nextval('mash.test_retry_attempts');
           RAISE EXCEPTION 'injected native transaction failure' USING ERRCODE='{state}';
         END $$"
    )))
    .execute(pool)
    .await
    .unwrap();
    let trigger = if deferred {
        "CREATE CONSTRAINT TRIGGER test_retry_abort AFTER INSERT ON mash.chats
         DEFERRABLE INITIALLY DEFERRED FOR EACH ROW
         EXECUTE FUNCTION mash.test_retry_abort()"
    } else {
        "CREATE TRIGGER test_retry_abort AFTER INSERT ON mash.chats
         FOR EACH ROW EXECUTE FUNCTION mash.test_retry_abort()"
    };
    sqlx::raw_sql(AssertSqlSafe(trigger))
        .execute(pool)
        .await
        .unwrap();
}

async fn assert_rollback(store: &HistoryStore, identity: &Identity) {
    let state: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT ingestion_sequence,revision,
         (SELECT count(*) FROM mash.ingestion_receipts WHERE group_id=$1 AND node_id=$2),
         (SELECT count(*) FROM mash.ingestion_attempts WHERE group_id=$1 AND node_id=$2),
         (SELECT count(*) FROM mash.source_contributions WHERE group_id=$1 AND node_id=$2)
         FROM mash.machines WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(state, (3, 0, 3, 1, 0));
    assert!(
        store
            .chat_messages(identity, "chat")
            .await
            .unwrap()
            .is_empty()
    );
    super::super::message_analytics::assert_projection(store, identity).await;
}

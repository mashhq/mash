//! A source commit rewrites its whole chat, so its statements run under the
//! bulk limit, not the pool's 30 seconds that stopped a large chat's rewrite
//! on every attempt while the disk was busy.
use super::tests::{begin, message, start, upload};
use super::{HistoryStore, Identity};
use crate::message_context::MessageContext;
use mash_silver::ingestion::Command;

const NODE: &str = "statement-limit";

/// Record the limits in force whenever this test's chat row is deleted. The
/// trigger stays in the disposable database: dropping it would lock the chats
/// table under concurrently running tests.
async fn watch_chat_deletes(store: &HistoryStore) {
    sqlx::raw_sql(
        "CREATE TABLE IF NOT EXISTS public.mash_test_statement_limits(
             group_id text NOT NULL, statement_timeout text NOT NULL, lock_timeout text NOT NULL);
         CREATE OR REPLACE FUNCTION public.mash_test_statement_limit() RETURNS trigger
         LANGUAGE plpgsql AS $$
         BEGIN
             IF OLD.node_id = 'statement-limit' THEN
                 INSERT INTO public.mash_test_statement_limits
                 VALUES (OLD.group_id, current_setting('statement_timeout'), current_setting('lock_timeout'));
             END IF;
             RETURN OLD;
         END $$;
         CREATE OR REPLACE TRIGGER mash_test_statement_limit BEFORE DELETE ON mash.chats
             FOR EACH ROW EXECUTE FUNCTION public.mash_test_statement_limit();",
    )
    .execute(&store.pool)
    .await
    .unwrap();
}

async fn commit(store: &HistoryStore, identity: &Identity, sequence: &mut u64, scan: &str) {
    let attempt = format!("{scan}-attempt");
    let mut row = message("rewritten");
    row.context = MessageContext::Linear;
    let commands = [
        start(scan),
        begin(scan, &attempt),
        Command::AppendMessages {
            attempt: attempt.clone(),
            offset: 0,
            messages: vec![row],
        },
        Command::CommitSource {
            attempt,
            messages: 1,
        },
    ];
    for command in commands {
        *sequence += 1;
        let receipt = store
            .ingest(identity, &upload(*sequence, command))
            .await
            .unwrap();
        assert_eq!(receipt.outcome, mash_silver::ingestion::Outcome::Applied);
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_ingestion_rewrites_a_chat_under_the_bulk_statement_limit() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let identity = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: NODE.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    watch_chat_deletes(&store).await;
    let mut sequence = 0;
    commit(&store, &identity, &mut sequence, "first").await;
    // Committing the source again deletes the stored chat, cascading through
    // its messages, before writing it again.
    commit(&store, &identity, &mut sequence, "second").await;
    let limits: Vec<(String, String)> = sqlx::query_as(
        "SELECT statement_timeout,lock_timeout FROM public.mash_test_statement_limits WHERE group_id=$1",
    )
    .bind(&identity.group_id)
    .fetch_all(&store.pool)
    .await
    .unwrap();
    assert_eq!(limits, [("10min".to_owned(), "30s".to_owned())]);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(&identity.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_bulk_limit_ends_with_its_transaction() {
    let store = HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap();
    let mut connection = store.pool.acquire().await.unwrap();
    let settings = "SELECT current_setting('statement_timeout'),current_setting('lock_timeout')";
    let mut transaction = sqlx::Connection::begin(&mut *connection).await.unwrap();
    crate::history::bulk_limits(&mut transaction).await.unwrap();
    let inside: (String, String) = sqlx::query_as(settings)
        .fetch_one(&mut *transaction)
        .await
        .unwrap();
    assert_eq!(inside, ("10min".to_owned(), "30s".to_owned()));
    transaction.commit().await.unwrap();
    let after: (String, String) = sqlx::query_as(settings)
        .fetch_one(&mut *connection)
        .await
        .unwrap();
    assert_eq!(after, ("30s".to_owned(), "0".to_owned()));
}

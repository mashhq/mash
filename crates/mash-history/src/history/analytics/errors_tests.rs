//! What a mistaken analytical query is told, against a real database: the
//! database's words about the query as written, final rather than retryable,
//! and nothing of the wrapper or of history outside the caller's scope.
use super::tests::{fixture, query};
use crate::{AppError, ErrorKind, history::HistoryStore, shared::server::Identity};

/// Words an explanation must never contain: the wrapper, its relations,
/// schemas, roles and scope parameters.
const INTERNAL: [&str; 6] = [
    "mash_query",
    "mash_analytics",
    "analytics_reader",
    "mash.",
    "$1",
    "$2",
];

async fn fail(store: &HistoryStore, identity: &Identity, sql: &str) -> AppError {
    store
        .analyze(
            identity,
            std::slice::from_ref(&identity.node_id),
            &query(sql),
        )
        .await
        .expect_err(sql)
}

fn mistake(error: &AppError, sql: &str) -> String {
    let message = &error.error.message;
    assert_eq!(error.error.kind, ErrorKind::Usage, "{sql}: {message}");
    assert!(!error.error.retryable, "{sql}");
    assert_eq!(error.code, 2, "{sql}");
    for internal in INTERNAL {
        assert!(!message.contains(internal), "{sql}: {message}");
    }
    message.clone()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_errors_explain_query_mistakes_in_the_query_s_terms() {
    let (store, identity) = fixture().await;
    for (sql, expected) in [
        (
            "select provider from chats",
            vec![
                "column \"provider\" does not exist (line 1, column 8)",
                "chats has columns: source_id, id, agent,",
            ],
        ),
        (
            "SELECT id,\n  created_at FROM chats",
            vec![
                "(line 2, column 3)",
                "created_at is a column of messages, turns",
                "started_at",
            ],
        ),
        (
            "SELECT c.agnet FROM chats c",
            vec![
                "column c.agnet does not exist (line 1, column 8)",
                "Did you mean agent?",
            ],
        ),
        (
            "WITH recent AS (SELECT id FROM chats) SELECT recent.title FROM recent",
            vec!["column recent.title does not exist", "(line 1, column 46)"],
        ),
        (
            "SELECT x.id FROM chats",
            vec![
                "missing FROM-clause entry for table \"x\" (line 1, column 8)",
                "Analytics reads these views",
            ],
        ),
        (
            "SELECT agent + 1 FROM chats",
            vec![
                "operator does not exist: text + integer",
                "(line 1, column 14)",
            ],
        ),
        (
            "SELECT agent, count(*) FROM chats GROUP BY title",
            vec![
                "column \"chats.agent\" must appear in the GROUP BY clause",
                "(line 1, column 8)",
            ],
        ),
        (
            "SELECT round(agent) FROM chats",
            vec![
                "function round(text) does not exist (line 1, column 8)",
                "explicit type casts",
            ],
        ),
        (
            "SELECT * FROM chat",
            vec!["unknown table chat. Did you mean chats?", "memory_records"],
        ),
        (
            "SELECT pg_sleep(1)",
            vec![
                "function pg_sleep() is not available in analytics",
                "date_trunc",
            ],
        ),
        (
            "SELECT agent FROM chats WHERE agent = = 'x'",
            vec![
                "invalid analytical SQL syntax: Expected: an expression, found: =",
                "Line: 1, Column: 39",
            ],
        ),
    ] {
        let message = mistake(&fail(&store, &identity, sql).await, sql);
        for part in expected {
            assert!(message.contains(part), "{sql}: {message}");
        }
    }
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_errors_never_repeat_values_or_another_group_s_history() {
    let (store, identity) = fixture().await;
    let (other, other_identity) = super::tests::fixture_in(store.clone()).await;
    let mut chat = other.chat(&other_identity, "chat").await.unwrap().unwrap();
    chat.title = Some("other-group-secret".into());
    let messages = other.chat_messages(&other_identity, "chat").await.unwrap();
    let mut transaction = other.write(&other_identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &other_identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    for sql in [
        "SELECT title::int FROM chats",
        "SELECT CAST(content AS integer) FROM messages",
        "SELECT to_timestamp(title, 'YYYY') FROM chats",
        "SELECT 1 / (length(title) - length(title)) FROM chats",
        "SELECT agent FROM chats WHERE title::int > 0",
    ] {
        let message = mistake(&fail(&store, &identity, sql).await, sql);
        for value in ["Postgres analysis", "Question", "other-group-secret"] {
            assert!(!message.contains(value), "{sql}: {message}");
        }
    }
    let message = mistake(
        &fail(&store, &identity, "SELECT title::int FROM chats").await,
        "cast",
    );
    assert!(
        message.starts_with("invalid input syntax for type integer"),
        "{message}"
    );
    let message = mistake(
        &fail(
            &store,
            &identity,
            "SELECT 1 / (length(title) - length(title)) FROM chats",
        )
        .await,
        "division",
    );
    assert!(message.starts_with("division by zero"), "{message}");
    // The scope's own columns are not the caller's to read, and are not named.
    let message = mistake(
        &fail(&store, &identity, "SELECT group_id FROM chats").await,
        "scope",
    );
    assert!(
        message.starts_with("column \"group_id\" does not exist"),
        "{message}"
    );
    store.retire(&identity).await.unwrap();
    other.retire(&other_identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_analytics_errors_report_the_time_limit_as_its_own_final_kind() {
    let (store, identity) = fixture().await;
    let mut request = query(
        "SELECT count(*) FROM messages a, messages b, messages c, messages d, messages e, messages f, messages g, messages h, messages i, messages j, messages k, messages l, messages m, messages n",
    );
    request.limits.timeout_ms = 50;
    let error = store
        .analyze(&identity, std::slice::from_ref(&identity.node_id), &request)
        .await
        .unwrap_err();
    assert_eq!(
        error.error.kind,
        ErrorKind::QueryTimeout,
        "{}",
        error.error.message
    );
    assert!(!error.error.retryable);
    assert!(
        error.error.message.contains("within its 0.05 s time limit"),
        "{}",
        error.error.message
    );
    store.retire(&identity).await.unwrap();
}

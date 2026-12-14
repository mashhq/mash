//! The usage log in PostgreSQL: what an event keeps, retention, forgetting,
//! clearing and the group each event belongs to.
use super::{Event, Operation, Outcome, Reference, Via};
use crate::history::{HistoryStore, token};
use crate::shared::protocol::{ChatRecord, MessageRecord};
use crate::shared::server::Identity;
use mash_model::caller::Kind;

mod ordering;

async fn store() -> HistoryStore {
    HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap()
}

async fn machine(store: &HistoryStore, group: &str, node: &str) -> Identity {
    let identity = Identity {
        group_id: group.into(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    identity
}

fn chat(node: &str, chat: &str, rank: u32) -> Reference {
    Reference {
        node: node.into(),
        chat: Some(chat.into()),
        message: Some(format!("{chat}-message")),
        rank: Some(rank),
        via: Some(Via::Lexical),
        ..Reference::default()
    }
}

fn event(identity: &Identity, at_ms: i64, results: Vec<Reference>) -> Event {
    Event {
        group_id: identity.group_id.clone(),
        node_id: identity.node_id.clone(),
        at_ms,
        operation: Operation::Search,
        caller: Some(Kind::Mcp),
        client: Some("claude-code".into()),
        client_version: Some("2.1.0".into()),
        mash_version: Some("0.5.0".into()),
        caller_session: Some("session-1".into()),
        call_id: None,
        query: Some("deploy steps".into()),
        parameters: serde_json::json!({"days": 7}),
        outcome: Outcome::Ok,
        error_kind: None,
        result_count: Some(u64::try_from(results.len()).unwrap()),
        results,
        latency_ms: 12,
    }
}

/// Each event of `group`, oldest first: its operation, query and results.
async fn events(
    store: &HistoryStore,
    group: &str,
) -> Vec<(String, Option<String>, serde_json::Value)> {
    sqlx::query_as(
        "SELECT operation,query,results FROM mash.usage_events WHERE group_id=$1 ORDER BY occurred_at,id",
    )
    .bind(group)
    .fetch_all(&store.pool)
    .await
    .unwrap()
    .into_iter()
    .map(|(operation, query, results): (String, Option<String>, sqlx::types::Json<serde_json::Value>)| {
        (operation, query, results.0)
    })
    .collect()
}

async fn remove(store: &HistoryStore, group: &str) {
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1")
        .bind(group)
        .execute(&store.pool)
        .await
        .unwrap();
}

/// A chat with one message on `identity`'s machine.
async fn write_chat(store: &HistoryStore, identity: &Identity, id: &str) {
    let chat = ChatRecord {
        delivery: None,
        id: id.into(),
        provider: crate::provider::Provider::Codex,
        title: Some("Usage".into()),
        project: None,
        repository: None,
        created_at: Some(1000),
        updated_at: Some(1000),
        enrichment: None,
        subagent: None,
        started: mash_model::chat_start::ChatStart::default(),
    };
    let message = MessageRecord {
        source: None,
        id: format!("{id}-message"),
        chat_id: id.into(),
        ordinal: 0,
        role: crate::role::Role::User,
        content: "How do I deploy?".into(),
        projection: "How do I deploy?".into(),
        created_at: Some(1000),
        context: crate::message_context::MessageContext::Linear,
        attachments: Vec::new(),
        tools: crate::tools::Activity::default(),
        generation: None,
        vector: None,
        origin: mash_model::message_origin::MessageOrigin::Person,
    };
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, identity, &chat, &[message])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_usage_keeps_bounded_events_of_admitted_machines_only() {
    let store = store().await;
    let group = token().unwrap();
    let asking = machine(&store, &group, "asking").await;
    let mut long = event(
        &asking,
        1000,
        (0..60).map(|rank| chat("holder", "c", rank)).collect(),
    );
    long.query = Some("é".repeat(super::MAX_QUERY_BYTES));
    long.parameters = serde_json::json!({"filter": "x".repeat(super::MAX_PARAMETER_BYTES)});
    let stranger = Identity {
        node_id: "never-admitted".into(),
        ..asking.clone()
    };
    let kept = store
        .record_usage(&[long, event(&stranger, 1000, Vec::new())])
        .await
        .unwrap();
    assert_eq!(kept, 1, "a machine without history is not recorded");

    let row: (Option<String>, sqlx::types::Json<serde_json::Value>, i64, Option<i64>, String, Option<String>) =
        sqlx::query_as(
            "SELECT query,parameters,jsonb_array_length(results)::bigint,result_count,caller,caller_session
             FROM mash.usage_events WHERE group_id=$1",
        )
        .bind(&group)
        .fetch_one(&store.pool)
        .await
        .unwrap();
    let query = row.0.unwrap();
    assert!(query.len() <= super::MAX_QUERY_BYTES && query.starts_with('é'));
    assert!(row.1.0.get("omitted_bytes").is_some(), "{:?}", row.1.0);
    assert_eq!(row.2, i64::try_from(super::MAX_REFERENCES).unwrap());
    assert_eq!(
        row.3,
        Some(60),
        "the count is the answer's, not the references kept"
    );
    assert_eq!(
        (row.4.as_str(), row.5.as_deref()),
        ("mcp", Some("session-1"))
    );
    remove(&store, &group).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_usage_retention_deletes_only_events_older_than_its_cutoff() {
    let store = store().await;
    let group = token().unwrap();
    let asking = machine(&store, &group, "asking").await;
    // Retention is service-wide: these times are before any other test's.
    let events_at = [-3_000, -2_000, -1_000].map(|at| event(&asking, at, Vec::new()));
    store.record_usage(&events_at).await.unwrap();
    // In batches: the caller repeats while a whole batch went.
    assert_eq!(store.prune_usage(-1_500, 1).await.unwrap(), 1);
    assert_eq!(store.prune_usage(-1_500, 1).await.unwrap(), 1);
    assert_eq!(store.prune_usage(-1_500, 1).await.unwrap(), 0);
    let left: Vec<i64> =
        sqlx::query_scalar("SELECT occurred_at FROM mash.usage_events WHERE group_id=$1")
            .bind(&group)
            .fetch_all(&store.pool)
            .await
            .unwrap();
    assert_eq!(left, [-1_000]);
    remove(&store, &group).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_usage_forgetting_a_chat_deletes_every_event_of_the_group_that_named_it() {
    let store = store().await;
    let group = token().unwrap();
    let holder = machine(&store, &group, "holder").await;
    let asking = machine(&store, &group, "asking").await;
    write_chat(&store, &holder, "forgotten").await;
    write_chat(&store, &holder, "kept").await;
    let other_group = token().unwrap();
    let elsewhere = machine(&store, &other_group, "holder").await;
    store
        .record_usage(&[
            event(
                &asking,
                1,
                vec![chat("holder", "kept", 0), chat("holder", "forgotten", 1)],
            ),
            event(&holder, 2, vec![chat("holder", "kept", 0)]),
            // A request that named the chat without a rank, such as a page of it.
            event(
                &asking,
                3,
                vec![Reference {
                    node: "holder".into(),
                    chat: Some("forgotten".into()),
                    ..Reference::default()
                }],
            ),
            // The same chat ID on another machine, and in another group.
            event(&asking, 4, vec![chat("asking", "forgotten", 0)]),
            event(&elsewhere, 5, vec![chat("holder", "forgotten", 0)]),
        ])
        .await
        .unwrap();
    // Events the chat made: its agent's session is its ID or recorded session.
    let made = |by: &Identity, at_ms, session: &str| Event {
        caller_session: Some(session.into()),
        ..event(by, at_ms, Vec::new())
    };
    sqlx::query(
        "UPDATE mash.chats SET source_session='agent-session' WHERE group_id=$1 AND id='forgotten'",
    )
    .bind(&group)
    .execute(&store.pool)
    .await
    .unwrap();
    store
        .record_usage(&[
            made(&holder, 10, "forgotten"),
            made(&holder, 11, "agent-session"),
            // Another machine's chat of the same session is not this one.
            made(&asking, 12, "agent-session"),
        ])
        .await
        .unwrap();
    assert!(store.forget(&holder, "forgotten").await.unwrap().forgotten);
    let left = events(&store, &group).await;
    assert_eq!(left.len(), 3, "{left:?}");
    assert_eq!(left[0].2[0]["chat"], "kept");
    assert_eq!(left[1].2[0]["node"], "asking");
    assert_eq!(left[2].2, serde_json::json!([]));
    assert_eq!(events(&store, &other_group).await.len(), 1);

    // An event that waited while the forget committed is not kept, and one
    // written past the guard goes at the next retention run.
    let kept = store
        .record_usage(&[event(&asking, 6, vec![chat("holder", "forgotten", 0)])])
        .await
        .unwrap();
    assert_eq!(kept, 0);
    sqlx::query(
        "INSERT INTO mash.usage_events(group_id,node_id,occurred_at,operation,outcome,results,latency_ms)
         VALUES($1,'asking',7,'search','ok','[{\"node\":\"holder\",\"chat\":\"forgotten\"}]',0)",
    )
    .bind(&group)
    .execute(&store.pool)
    .await
    .unwrap();
    assert_eq!(events(&store, &group).await.len(), 4);
    store.prune_usage(i64::MIN, 100).await.unwrap();
    assert_eq!(events(&store, &group).await.len(), 3);
    remove(&store, &group).await;
    remove(&store, &other_group).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_usage_forgetting_a_memory_deletes_the_events_that_named_it() {
    let store = store().await;
    let group = token().unwrap();
    let holder = machine(&store, &group, "holder").await;
    let record = |id: &str| Reference {
        node: "holder".into(),
        record: Some(id.into()),
        rank: Some(0),
        ..Reference::default()
    };
    store
        .record_usage(&[
            event(&holder, 1, vec![record("forgotten")]),
            event(&holder, 2, vec![record("kept")]),
        ])
        .await
        .unwrap();
    let mut transaction = store.write(&holder).await.unwrap();
    let purged =
        crate::history::records::mutation::purge(&mut transaction, &holder, "forgotten", &[])
            .await
            .unwrap();
    assert!(purged);
    transaction.commit().await.unwrap();
    let left = events(&store, &group).await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].2[0]["record"], "kept");
    remove(&store, &group).await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_usage_clearing_deletes_the_whole_group_log_and_only_it() {
    let store = store().await;
    let group = token().unwrap();
    let other = token().unwrap();
    let first = machine(&store, &group, "first").await;
    let second = machine(&store, &group, "second").await;
    let elsewhere = machine(&store, &other, "first").await;
    store
        .record_usage(&[
            event(&first, 1, Vec::new()),
            event(&second, 2, Vec::new()),
            event(&elsewhere, 3, Vec::new()),
        ])
        .await
        .unwrap();
    assert_eq!(store.clear_usage(&group).await.unwrap(), 2);
    assert_eq!(events(&store, &group).await.len(), 0);
    assert_eq!(events(&store, &other).await.len(), 1);
    // Removing a machine removes its events with its history.
    remove(&store, &other).await;
    assert_eq!(events(&store, &other).await.len(), 0);
    remove(&store, &group).await;
}

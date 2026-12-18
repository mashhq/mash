use super::{chat, message};
use crate::{
    history::{HistoryStore, replace_chat, token, writing},
    role::Role,
    shared::{protocol::MessageRecord, server::Identity},
};

pub(in crate::history) async fn assert_projection(store: &HistoryStore, identity: &Identity) {
    let differences: i64 = sqlx::query_scalar(
        "WITH canonical AS (
             SELECT to_jsonb(m)-'digest'-'input' AS row FROM mash.messages m WHERE group_id=$1 AND node_id=$2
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

/// How many analytical rows this machine has.
async fn projected(store: &HistoryStore, identity: &Identity) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM mash.message_analytics WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap()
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

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_message_analytics_replacement_correction_forget_and_retire_are_atomic() {
    let store = HistoryStore::for_test().await.unwrap();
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
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_message_analytics_ingest_preserves_signed_milliseconds_and_cascades() {
    let store = HistoryStore::for_test().await.unwrap();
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
    assert_eq!(projected(&store, &identity).await, 7);
    store.retire(&identity).await.unwrap();
    assert_eq!(projected(&store, &identity).await, 0);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_message_analytics_failure_between_canonical_and_projection_rolls_back() {
    let store = HistoryStore::for_test().await.unwrap();
    let identity = Identity {
        group_id: token().unwrap(),
        node_id: "rollback".into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    let original = [message("retained", 0, Role::User)];
    replace(&store, &identity, &original).await;
    let mut other = chat();
    other.id = "other".into();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &other, &[])
        .await
        .unwrap();
    let chat = chat();
    let mut write = writing::begin_chat(&mut transaction, &identity, &chat)
        .await
        .unwrap()
        .unwrap();
    write
        .message(
            &mut transaction,
            &identity,
            &chat,
            &message("new", 0, Role::User),
        )
        .await
        .unwrap();
    // The test transaction creates a duplicate only in the derived relation,
    // filed under another chat so the write cannot take it for its own.
    // Finishing must fail at its real insert and the outer rollback must
    // restore both the canonical history and the prior projection.
    sqlx::query("INSERT INTO mash.message_analytics(group_id,node_id,id,chat_id,ordinal,role,created_at,dialogue_characters,has_dialogue,projection_present,partition_key) SELECT group_id,node_id,id,'other',ordinal,role,created_at,dialogue_characters,has_dialogue,projection_present,coalesce(created_at,0) FROM mash.messages WHERE group_id=$1 AND node_id=$2 AND chat_id=$3 AND id='new'")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(&chat.id)
        .execute(&mut *transaction)
        .await
        .unwrap();
    let error = write
        .finish(&mut transaction, &identity, &chat)
        .await
        .unwrap_err();
    assert!(error.error.message.contains("23505"));
    transaction.rollback().await.unwrap();
    assert_messages(&store, &identity, &original).await;
    assert_projection(&store, &identity).await;
    store.retire(&identity).await.unwrap();
}

#[test]
fn message_analytics_projection_routes_only_scoped_candidate_and_date_scans() {
    let scope = include_str!("../analytics/scope.sql");
    let authorized_view = "mash_analytics_v1.message_analytics";
    assert!(!scope.contains("mash.message_analytics"));
    assert!(!scope.contains("mash.authorized_message_analytics"));
    assert_eq!(scope.matches(authorized_view).count(), 2);
    let mut scans = scope
        .split("\n), ")
        .filter(|cte| cte.contains(authorized_view));
    let candidate = scans.next().unwrap();
    assert!(candidate.starts_with("mash_query_candidate_messages AS "));
    assert!(candidate.contains("FROM mash_analytics_v1.message_analytics m"));
    assert!(candidate.contains("WHERE m.group_id=$1"));
    assert!(candidate.contains("FROM mash_query_candidate_chats c"));
    assert!(candidate.contains("(c.group_id,c.node_id,c.id)=(m.group_id,m.node_id,m.chat_id)"));
    let dated = scans.next().unwrap();
    assert!(dated.starts_with("mash_query_date_chat_keys AS "));
    assert!(dated.contains("SELECT DISTINCT m.group_id,m.node_id,m.chat_id"));
    assert!(dated.contains("FROM mash_analytics_v1.message_analytics m"));
    assert!(dated.contains("WHERE m.group_id=$1 AND m.created_at_ms IS NOT NULL"));
    assert!(dated.contains("m.partition_key>=($2->'selection'->>'start')::bigint"));
    assert!(dated.contains("m.partition_key<($2->'selection'->>'end')::bigint"));
    assert!(scans.next().is_none());
    assert!(scope.contains(
        "(c.group_id,c.node_id,c.id) IN (SELECT group_id,node_id,chat_id FROM mash_query_date_chat_keys)"
    ));
    assert_eq!(
        scope.matches("FROM mash_analytics_v1.messages m").count(),
        2
    );
    let schema = include_str!("../../../migrations/23_history.sql");
    assert!(schema.contains(
        "FOREIGN KEY (group_id, node_id, chat_id) REFERENCES mash.chats(group_id, node_id, id) ON DELETE CASCADE"
    ));
    assert!(!include_str!("../writing_analytics.sql").contains("to_timestamp"));
}

fn code(error: &sqlx::Error) -> Option<String> {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .map(std::borrow::Cow::into_owned)
}

/// Three chats of four messages each: undated, before 1970, in the first week
/// and in a later one. The chat named `hidden` is tombstoned but still stored.
async fn populate(store: &HistoryStore, identity: &Identity) {
    store.admit(identity).await.unwrap();
    let mut transaction = store.write(identity).await.unwrap();
    for name in ["chat", "hidden", "dropped"] {
        let mut chat = chat();
        chat.id = name.into();
        let messages: Vec<_> = [None, Some(-1), Some(1000), Some(1_814_400_001)]
            .into_iter()
            .enumerate()
            .map(|(index, created_at)| {
                let mut row = message(
                    &format!("{name}-{index}"),
                    i64::try_from(index).unwrap(),
                    Role::User,
                );
                row.chat_id = name.into();
                row.created_at = created_at;
                row
            })
            .collect();
        replace_chat(&mut transaction, identity, &chat, &messages)
            .await
            .unwrap();
    }
    sqlx::query(
        "INSERT INTO mash.tombstones(group_id,node_id,provider,chat_id,forgotten_at)
         VALUES($1,$2,'codex','hidden',0)",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();
}

/// The table's keys and indexes, and what its constraints refuse.
async fn assert_keys_and_checks(store: &HistoryStore, identity: &Identity) {
    let constraints: Vec<String> = sqlx::query_scalar(
        "SELECT pg_get_constraintdef(oid) FROM pg_constraint
         WHERE conrelid='mash.message_analytics'::regclass AND contype IN ('f','p') ORDER BY 1",
    )
    .fetch_all(&store.pool)
    .await
    .unwrap();
    assert_eq!(
        constraints,
        [
            "FOREIGN KEY (group_id, node_id, chat_id) REFERENCES mash.chats(group_id, node_id, id) ON DELETE CASCADE",
            "PRIMARY KEY (group_id, node_id, id, partition_key)",
        ]
    );
    let indexes: Vec<(String, String)> = sqlx::query_as(
        "SELECT indexname::text,indexdef FROM pg_indexes
         WHERE schemaname='mash' AND tablename='message_analytics' ORDER BY 1",
    )
    .fetch_all(&store.pool)
    .await
    .unwrap();
    let keys = [
        ("message_analytics_chat", "(group_id, node_id, chat_id)"),
        (
            "message_analytics_dialogue_time",
            "(group_id, partition_key) INCLUDE (node_id, chat_id, id, role, origin, ordinal, created_at, dialogue_characters, content_fingerprint) WHERE has_dialogue",
        ),
        (
            "message_analytics_nul",
            "(group_id, node_id, chat_id) WHERE analytical_nul",
        ),
        (
            "message_analytics_partition_key_idx",
            "(partition_key DESC)",
        ),
        (
            "message_analytics_pkey",
            "(group_id, node_id, id, partition_key)",
        ),
    ];
    assert_eq!(indexes.len(), keys.len(), "{indexes:?}");
    for ((name, definition), (expected, key)) in indexes.iter().zip(keys) {
        assert!(name == expected && definition.ends_with(key), "{indexes:?}");
    }
    let copy = "INSERT INTO mash.message_analytics
         SELECT (jsonb_populate_record(m,$3::jsonb)).* FROM mash.message_analytics m
         WHERE (group_id,node_id,id)=($1,$2,'chat-2')";
    for (change, violation) in [
        // The same row again, its key outside its timestamp, a negative
        // ordinal, a message that is its own parent, an absent chat and a
        // missing role.
        ("{}", "23505"),
        (r#"{"id":"other","partition_key":1001}"#, "23514"),
        (r#"{"id":"other","ordinal":-1}"#, "23514"),
        (r#"{"id":"other","context_parent":"other"}"#, "23514"),
        (r#"{"id":"other","chat_id":"absent"}"#, "23503"),
        (r#"{"id":"other","role":null}"#, "23502"),
    ] {
        let error = sqlx::query(copy)
            .bind(&identity.group_id)
            .bind(&identity.node_id)
            .bind(change)
            .execute(&store.pool)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some(violation), "{change}");
    }
}

/// The reader reaches the published view and nothing beneath it, whatever
/// relations hold the rows, and the view shows only what a session is
/// authorized for.
async fn assert_reader_boundary(store: &HistoryStore, first: &Identity, second: &Identity) {
    let readable: Vec<String> = sqlx::query_scalar(
        "SELECT c.oid::regclass::text FROM pg_class c
         WHERE c.relnamespace='mash'::regnamespace AND c.relkind IN ('r','p','v')
           AND c.relname LIKE '%message_analytics%'
           AND has_table_privilege('mash_analytics_reader',c.oid,'SELECT')",
    )
    .fetch_all(&store.pool)
    .await
    .unwrap();
    assert!(readable.is_empty(), "{readable:?}");
    let mut reader = store
        .analytics_pool
        .as_ref()
        .unwrap()
        .acquire()
        .await
        .unwrap();
    for relation in [
        "mash.message_analytics",
        "mash.authorized_message_analytics",
    ] {
        let error = sqlx::query(sqlx::AssertSqlSafe(format!("SELECT * FROM {relation}")))
            .execute(&mut *reader)
            .await
            .unwrap_err();
        assert_eq!(code(&error).as_deref(), Some("42501"), "{relation}");
    }
    // Without an authorized session the published view is empty, not refused.
    let unauthorized: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash_analytics_v1.message_analytics")
            .fetch_one(&mut *reader)
            .await
            .unwrap();
    assert_eq!(unauthorized, 0);
    drop(reader);
    for (nodes, machines) in [
        (vec![first.node_id.clone()], 1),
        (vec![first.node_id.clone(), second.node_id.clone()], 2),
    ] {
        let mut session = store
            .analytics_session(&first.group_id, &nodes, 10_000)
            .await
            .unwrap();
        let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
            "SELECT group_id,node_id,chat_id,dialogue_text
             FROM mash_analytics_v1.message_analytics ORDER BY node_id,id",
        )
        .fetch_all(session.connection())
        .await
        .unwrap();
        session.finish().await.unwrap();
        // Two chats of four messages per machine: the tombstoned one is hidden.
        assert_eq!(rows.len(), machines * 8);
        assert!(rows.iter().all(|(group, node, chat, text)| {
            *group == first.group_id
                && nodes.contains(node)
                && chat != "hidden"
                && text
                    .as_deref()
                    .is_some_and(|text| text.starts_with("content "))
        }));
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_message_analytics_keeps_keys_checks_cascades_and_reader_boundary() {
    let store = HistoryStore::for_test_with_analytics().await.unwrap();
    let first = Identity {
        group_id: token().unwrap(),
        node_id: "first".into(),
        generation: String::new(),
        dimensions: 384,
    };
    let second = Identity {
        node_id: "second".into(),
        ..first.clone()
    };
    let elsewhere = Identity {
        group_id: token().unwrap(),
        ..first.clone()
    };
    for identity in [&first, &second, &elsewhere] {
        populate(&store, identity).await;
        assert_projection(&store, identity).await;
        assert_eq!(projected(&store, identity).await, 12);
    }
    assert_keys_and_checks(&store, &first).await;
    assert_reader_boundary(&store, &first, &second).await;

    // Rows follow their chat and their machine, and no other machine's.
    sqlx::query("DELETE FROM mash.chats WHERE group_id=$1 AND id='dropped'")
        .bind(&first.group_id)
        .execute(&store.pool)
        .await
        .unwrap();
    assert_eq!(projected(&store, &first).await, 8);
    assert_eq!(projected(&store, &second).await, 8);
    sqlx::query("DELETE FROM mash.machines WHERE group_id=$1 AND node_id=$2")
        .bind(&second.group_id)
        .bind(&second.node_id)
        .execute(&store.pool)
        .await
        .unwrap();
    assert_eq!(projected(&store, &first).await, 8);
    assert_eq!(projected(&store, &second).await, 0);
    assert_eq!(projected(&store, &elsewhere).await, 12);
    for identity in [&first, &elsewhere] {
        store.retire(identity).await.unwrap();
        assert_eq!(projected(&store, identity).await, 0);
    }
}

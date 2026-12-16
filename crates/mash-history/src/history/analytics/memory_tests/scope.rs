//! Who sees memory rows, and what forgetting and changed evidence leave.
use super::{apply, cite, expected, note, read, store, text};
use crate::{
    history::{HistoryStore, analytics::Scalar, replace_chat},
    records::{self, AssertionRelation, Change, EvidenceUse, NoteState, Scope},
    shared::server::Identity,
};
use sqlx::AssertSqlSafe;

const VIEWS: [&str; 4] = [
    "memory_records",
    "memory_events",
    "memory_links",
    "memories",
];

async fn counts(store: &HistoryStore, identity: &Identity, nodes: &[String]) -> Vec<Vec<Scalar>> {
    read(store, identity, nodes, "SELECT (SELECT count(*) FROM memory_records) AS records,(SELECT count(*) FROM memory_events) AS events,(SELECT count(*) FROM memory_links) AS links,(SELECT count(*) FROM memories) AS memories").await
}

async fn create(
    store: &HistoryStore,
    identity: &Identity,
    operation: &str,
    message: &str,
) -> records::Receipt {
    apply(
        store,
        identity,
        operation,
        Change::Create {
            scope: Scope::Personal,
            body: note(operation, NoteState::Active),
            evidence: vec![cite(message, EvidenceUse::Endorsement)],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    )
    .await
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_views_enforce_authorized_scope() {
    let (store, identity) = store().await;
    let laptop = Identity {
        node_id: "laptop".into(),
        ..identity.clone()
    };
    store.admit(&laptop).await.unwrap();
    super::codex_chat(&store, &laptop).await;
    let here = create(&store, &identity, "here", "message-0").await;
    let other = create(&store, &identity, "other", "message-1").await;
    apply(
        &store,
        &identity,
        "link",
        Change::Link {
            expected: expected(&here),
            target: expected(&other),
            relation: AssertionRelation::Supports,
        },
    )
    .await;
    create(&store, &laptop, "there", "codex-0").await;
    let both = [identity.node_id.clone(), laptop.node_id.clone()];
    let machines = read(
        &store,
        &identity,
        &both,
        "SELECT machine,agent,count(*) FROM memory_records GROUP BY machine,agent ORDER BY machine",
    )
    .await;
    assert_eq!(
        machines,
        [
            [text("analytics"), text("opencode"), Scalar::Integer(2)],
            [text("laptop"), text("codex"), Scalar::Integer(1)],
        ]
    );
    // A machine outside the authorization is invisible in every view, even
    // to SQL that names it.
    let one = [identity.node_id.clone()];
    assert_eq!(
        counts(&store, &identity, &one).await,
        [[
            Scalar::Integer(2),
            Scalar::Integer(3),
            Scalar::Integer(1),
            Scalar::Integer(2)
        ]]
    );
    let named = read(
        &store,
        &identity,
        &one,
        "SELECT count(*) FROM memory_events WHERE machine='laptop'",
    )
    .await;
    assert_eq!(named, [[Scalar::Integer(0)]]);
    let mut session = store
        .analytics_session(&identity.group_id, &one, 10_000)
        .await
        .unwrap();
    for view in VIEWS {
        let machines: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT DISTINCT node_id FROM mash_analytics_v1.{view}"
        )))
        .fetch_all(session.connection())
        .await
        .unwrap();
        assert_eq!(machines, ["analytics"], "{view}");
    }
    assert!(
        sqlx::query("SELECT * FROM mash.record_links")
            .execute(session.connection())
            .await
            .is_err()
    );
    session.finish().await.unwrap();
    // A reader connection without an installed authorization sees nothing.
    let mut connection = store
        .analytics_pool
        .as_ref()
        .unwrap()
        .acquire()
        .await
        .unwrap();
    for view in VIEWS {
        let count: i64 = sqlx::query_scalar(AssertSqlSafe(format!(
            "SELECT count(*) FROM mash_analytics_v1.{view}"
        )))
        .fetch_one(&mut *connection)
        .await
        .unwrap();
        assert_eq!(count, 0, "{view}");
    }
    drop(connection);
    store.retire(&laptop).await.unwrap();
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_views_drop_forgotten_records_and_flag_changed_evidence() {
    let (store, identity) = store().await;
    let nodes = [identity.node_id.clone()];
    let kept = create(&store, &identity, "kept", "message-0").await;
    let removed = create(&store, &identity, "removed", "message-1").await;
    let cited = create(&store, &identity, "cited", "codex-0").await;
    apply(
        &store,
        &identity,
        "link",
        Change::Link {
            expected: expected(&removed),
            target: expected(&kept),
            relation: AssertionRelation::Supports,
        },
    )
    .await;
    assert_eq!(
        counts(&store, &identity, &nodes).await,
        [[
            Scalar::Integer(3),
            Scalar::Integer(4),
            Scalar::Integer(1),
            Scalar::Integer(3)
        ]]
    );
    // Forgetting a record removes it, its history and its links.
    apply(
        &store,
        &identity,
        "forget",
        Change::Forget {
            expected: expected(&removed),
        },
    )
    .await;
    // Forgetting a chat removes every record citing it.
    store.forget(&identity, "codex-chat").await.unwrap();
    let ids = read(&store, &identity, &nodes, "SELECT id FROM memory_records UNION ALL SELECT record_id FROM memory_events UNION ALL SELECT record_id FROM memory_links").await;
    assert_eq!(ids, [[text(&kept.record_id)], [text(&kept.record_id)]]);
    assert!(!format!("{ids:?}").contains(&cited.record_id));

    // A cited message that changed leaves the record, marked, and takes it
    // out of `memories`.
    let chat = store.chat(&identity, "chat").await.unwrap().unwrap();
    let mut messages = store.chat_messages(&identity, "chat").await.unwrap();
    messages[0].content = "Question rewritten".into();
    messages[0].projection = "Question rewritten".into();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(&mut transaction, &identity, &chat, &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let stale = read(
        &store,
        &identity,
        &nodes,
        "SELECT id,evidence_current,agent FROM memory_records",
    )
    .await;
    assert_eq!(
        stale,
        [[
            text(&kept.record_id),
            Scalar::Boolean(false),
            text("opencode")
        ]]
    );
    assert_eq!(
        counts(&store, &identity, &nodes).await,
        [[
            Scalar::Integer(1),
            Scalar::Integer(1),
            Scalar::Integer(0),
            Scalar::Integer(0)
        ]]
    );
    store.retire(&identity).await.unwrap();
}

/// A selection keeps the records saved in its chats, with their history.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
async fn postgres_analytics_memory_views_follow_the_selected_chats() {
    let (store, identity) = store().await;
    let nodes = [identity.node_id.clone()];
    create(&store, &identity, "opencode", "message-0").await;
    let codex = create(&store, &identity, "codex", "codex-0").await;
    let mut request = super::query(
        "SELECT (SELECT string_agg(id,',') FROM memory_records) AS records,(SELECT count(*) FROM memory_events) AS events,(SELECT string_agg(id,',') FROM memories) AS memories",
    );
    request.selection = Some(super::super::QueryScope {
        agents: Some(vec![crate::provider::Provider::Codex]),
        ..Default::default()
    });
    let rows = store
        .analyze(&identity, &nodes, &request)
        .await
        .unwrap()
        .rows;
    assert_eq!(
        rows,
        [[
            text(&codex.record_id),
            Scalar::Integer(1),
            text(&codex.record_id)
        ]]
    );
    store.retire(&identity).await.unwrap();
}

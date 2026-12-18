use super::lookup::{fixture, key, query, read};
use super::*;
use crate::AppError;
use crate::history::analytics::{QueryScope, Scalar};
use crate::message_context::MessageContext;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_analytical_project_selection_accepts_catalogue_keys_and_folders() {
    let (store, identity) = fixture().await;
    let peer = machine(&store, &identity.group_id, "peer").await;
    ran(
        &store,
        &identity,
        "primary",
        1000,
        Some("/mine"),
        Some(MASHHQ),
    )
    .await;
    ran(&store, &peer, "fork", 2000, Some("/elsewhere"), Some(KOJAH)).await;
    ran(
        &store,
        &identity,
        "unrelated",
        3000,
        Some("/other"),
        Some("other/repo"),
    )
    .await;
    store
        .change_project(
            &identity,
            &Change::Join {
                identifier: address(KOJAH),
                project: address(MASHHQ),
            },
        )
        .await
        .unwrap();
    let nodes = [identity.node_id.clone(), peer.node_id.clone()];
    let mut request = query("SELECT chat_id FROM messages ORDER BY chat_id");
    for (projects, allowed, expected) in [
        (
            vec!["github.com/mashhq/mash"],
            nodes.as_slice(),
            vec!["fork", "primary"],
        ),
        (vec!["github.com/mashhq/mash"], &nodes[..1], vec!["primary"]),
        (vec!["/mine"], nodes.as_slice(), vec!["primary"]),
        (
            vec!["/mine", "github.com/mashhq/mash"],
            nodes.as_slice(),
            vec!["fork", "primary"],
        ),
        (vec![], nodes.as_slice(), vec![]),
    ] {
        request.selection = Some(QueryScope {
            start: Some(500),
            end: Some(2_000),
            projects: Some(projects.into_iter().map(str::to_owned).collect()),
            ..Default::default()
        });
        let rows = store
            .analyze(&identity, allowed, &request)
            .await
            .unwrap()
            .rows;
        assert_eq!(
            rows,
            expected
                .into_iter()
                .map(|id| vec![Scalar::Text(id.into())])
                .collect::<Vec<_>>(),
        );
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_project_lookup_empty_recalls_and_usage_retention() {
    use crate::history::tests::scratch::Scratch;
    use crate::history::usage::{Event, Operation, Outcome};
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let admin = std::env::var("MASH_TEST_POSTGRES_ADMIN_URL").unwrap();
    // Retention is service-wide: keep this test out of every other test's log.
    Scratch::run("project_usage", &url, &admin, async |scratch| {
        let store = HistoryStore::open_with_analytics(&scratch.url, &scratch.reader_url())
            .await
            .unwrap();
        let identity = machine(&store, "usage", "node").await;
        let event = Event {
            group_id: identity.group_id.clone(),
            node_id: identity.node_id.clone(),
            at_ms: 1000,
            operation: Operation::RecallRecords,
            caller: None,
            client: Some("codex".into()),
            client_version: None,
            mash_version: None,
            caller_session: None,
            call_id: None,
            query: None,
            parameters: serde_json::json!({"scope": {"kind": "repository", "identity": KOJAH}}),
            outcome: Outcome::Ok,
            error_kind: None,
            result_count: Some(0),
            results: Vec::new(),
            latency_ms: 1,
        };
        store
            .record_usage(std::slice::from_ref(&event))
            .await
            .unwrap();
        store
            .change_project(
                &identity,
                &Change::Join {
                    identifier: address(KOJAH),
                    project: address(MASHHQ),
                },
            )
            .await
            .unwrap();
        assert_eq!(
            read(&store, &identity, "SELECT project_key FROM memory_misses").await,
            vec![vec![Scalar::Text("github.com/mashhq/mash".into())]]
        );
        cleanup_lock_order(&store, &identity, store.clear_usage(&identity.group_id)).await;
        assert_eq!(key(&store, &identity, KOJAH).await, None);
        store.record_usage(&[event]).await.unwrap();
        cleanup_lock_order(&store, &identity, store.prune_usage(1001, 1000)).await;
        assert_eq!(key(&store, &identity, KOJAH).await, None);
        store.retire(&identity).await.unwrap();
        store.pool.close().await;
    })
    .await;
}

/// A retiring machine holds its group lock before cascading usage rows.
/// Cleanup must wait for that lock without already holding those rows.
async fn cleanup_lock_order(
    store: &HistoryStore,
    identity: &Identity,
    cleanup: impl std::future::Future<Output = Result<u64, AppError>>,
) {
    let mut transaction = store.pool.begin().await.unwrap();
    crate::history::projects::lookup::lock(&mut transaction, &identity.group_id)
        .await
        .unwrap();
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *transaction)
        .await
        .unwrap();
    tokio::pin!(cleanup);
    let blocked = async {
        loop {
            let waiting: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE $1=ANY(pg_blocking_pids(pid)))",
            )
            .bind(pid)
            .fetch_one(&store.pool)
            .await
            .unwrap();
            if waiting {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    tokio::select! {
        result = &mut cleanup => panic!("cleanup bypassed the group lock: {result:?}"),
        result = tokio::time::timeout(std::time::Duration::from_secs(10), blocked) => result.unwrap(),
    }
    let held: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM mash.usage_events WHERE group_id=$1 FOR UPDATE NOWAIT")
            .bind(&identity.group_id)
            .fetch_all(&mut *transaction)
            .await
            .unwrap();
    assert_eq!(held.len(), 1);
    transaction.commit().await.unwrap();
    assert_eq!(cleanup.await.unwrap(), 1);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_project_lookup_observed_renames_forget_and_rollback() {
    let (store, identity) = fixture().await;
    ran(&store, &identity, "chat", 1000, Some(CHECKOUT), Some(KOJAH)).await;
    store
        .observe_place(
            &identity,
            &Place {
                folder: CHECKOUT.into(),
                main_folder: None,
                origin: Some(MASHHQ.into()),
            },
            OFF,
        )
        .await
        .unwrap();
    assert_eq!(
        key(&store, &identity, KOJAH).await.as_deref(),
        Some("github.com/mashhq/mash")
    );
    store.forget(&identity, "chat").await.unwrap();
    assert_eq!(key(&store, &identity, KOJAH).await, None);
    let count: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.project_aliases WHERE group_id=$1 AND source='detected'",
    )
    .bind(&identity.group_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(count, 0);
    let mut transaction = store.write(&identity).await.unwrap();
    let record = ChatRecord {
        id: "aborted".into(),
        repository: Some(KOJAH.into()),
        ..chat()
    };
    let mut said = message("aborted", 0, Role::User);
    said.chat_id = "aborted".into();
    crate::history::replace_chat(&mut transaction, &identity, &record, &[said])
        .await
        .unwrap();
    transaction.rollback().await.unwrap();
    assert_eq!(key(&store, &identity, KOJAH).await, None);
    store.retire(&identity).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_project_lookup_serializes_new_places_with_alias_changes() {
    let (store, identity) = fixture().await;
    let other = machine(&store, &identity.group_id, "other").await;
    let mut transaction = store.write(&identity).await.unwrap();
    let record = ChatRecord {
        repository: Some(KOJAH.into()),
        ..chat()
    };
    crate::history::replace_chat(
        &mut transaction,
        &identity,
        &record,
        &[message("prompt", 0, Role::User)],
    )
    .await
    .unwrap();
    let change = Change::Join {
        identifier: address(KOJAH),
        project: address(MASHHQ),
    };
    let changing = store.change_project(&other, &change);
    // Both futures must complete without lock inversion; the alias refresh
    // reads the first writer's committed raw address after acquiring its lock.
    let (committed, changed) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        tokio::join!(transaction.commit(), changing)
    })
    .await
    .unwrap();
    committed.unwrap();
    changed.unwrap();
    assert_eq!(
        key(&store, &identity, KOJAH).await.as_deref(),
        Some("github.com/mashhq/mash")
    );
    store.retire(&identity).await.unwrap();
    store.retire(&other).await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_project_lookup_views_keep_scope_and_masking() {
    let (store, identity) = fixture().await;
    let other = machine(&store, &identity.group_id, "other").await;
    let outsider = machine(&store, &crate::history::token().unwrap(), "node").await;
    ran(&store, &identity, "chat", 1000, Some("/mine"), Some(KOJAH)).await;
    ran(
        &store,
        &other,
        "chat",
        1000,
        Some("/other"),
        Some("other/private"),
    )
    .await;
    ran(
        &store,
        &outsider,
        "chat",
        1000,
        Some("/outside"),
        Some("outside/private"),
    )
    .await;
    let secret = "ghp_abcdefghijklmnopqrstuvwxyzABCDEFGHIJ";
    store
        .change_project(
            &identity,
            &Change::Describe {
                project: address(KOJAH),
                name: Some(secret.into()),
                colour: None,
                icon: None,
            },
        )
        .await
        .unwrap();
    let visible = read(
        &store,
        &identity,
        "SELECT project_key,project_name FROM chats",
    )
    .await;
    assert_eq!(visible.len(), 1);
    assert_eq!(visible[0][1], Scalar::Text(Policy::ON.text(secret)));
    assert_ne!(visible[0][1], Scalar::Text(secret.into()));
    assert!(
        store
            .analyze(
                &identity,
                std::slice::from_ref(&identity.node_id),
                &query("SELECT value FROM mash.project_lookup")
            )
            .await
            .is_err()
    );
    for owner in [&identity, &other, &outsider] {
        store.retire(owner).await.unwrap();
    }
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL owner and analytical reader URLs"]
async fn postgres_analytics_message_parents_explain_skipped_turn_activity_and_rewinds() {
    let (store, identity) = fixture().await;
    let mut messages = vec![
        message("prompt", 0, Role::User),
        message("tool-call", 1, Role::Assistant),
        message("answer", 2, Role::Assistant),
        message("rewind", 3, Role::User),
        message("injected", 4, Role::User),
    ];
    messages[0].context = MessageContext::Root;
    messages[1].projection.clear();
    messages[1].context = MessageContext::Parent {
        id: "prompt".into(),
    };
    messages[2].context = MessageContext::Parent {
        id: "tool-call".into(),
    };
    messages[3].context = MessageContext::Root;
    messages[4].projection = "# AGENTS.md\nKeep the rules".into();
    let mut transaction = store.write(&identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, &identity, &chat(), &messages)
        .await
        .unwrap();
    transaction.commit().await.unwrap();
    let rows = read(
        &store,
        &identity,
        "SELECT id,context_parent,turn_id FROM messages ORDER BY ordinal",
    )
    .await;
    assert_eq!(rows[0][1], Scalar::Text(String::new()));
    assert_eq!(rows[1][1], Scalar::Text("prompt".into()));
    assert_eq!(rows[1][2], Scalar::Null);
    assert_eq!(rows[2][1], Scalar::Text("tool-call".into()));
    assert_eq!(rows[0][2], rows[2][2]);
    assert_eq!(rows[3][1], Scalar::Text(String::new()));
    assert_ne!(rows[0][2], rows[3][2]);
    assert_eq!(rows[4][1], Scalar::Null);
    assert_eq!(rows[4][2], Scalar::Null);
    store.retire(&identity).await.unwrap();
}

//! Background annotation's state in PostgreSQL: a chat is offered only once
//! quiet, without this version's annotation for its content, not left out
//! and not annotated within its quiet time; coverage reads a left-out chat
//! as excluded; a mark a stopped service left becomes a failure, never a
//! chat to send again; the person's pause outranks the service's; and a
//! forget takes the chat's exclusion and mark with it.
use super::tests::{facts, kept, rows};
use super::*;
use crate::history::analytics::Scalar;
use crate::history::{
    replace_chat,
    tests::{chat, message},
};
use crate::role::Role;
use crate::shared::protocol::annotations::background::{Exclusion, ExclusionKind, PausedBy};

const DIGEST: &str = "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";

async fn store() -> (HistoryStore, Identity) {
    let url = std::env::var("MASH_TEST_POSTGRES_URL").unwrap();
    let reader = std::env::var("MASH_TEST_ANALYTICS_POSTGRES_URL").unwrap();
    let store = HistoryStore::open_with_analytics(&url, &reader)
        .await
        .unwrap();
    let identity = crate::history::node_identity(&crate::history::token().unwrap(), "quiet");
    store.admit(&identity).await.unwrap();
    let mut transaction = store.write(&identity).await.unwrap();
    replace_chat(
        &mut transaction,
        &identity,
        &chat(),
        &[
            message("ask", 0, Role::User),
            message("reply", 1, Role::Assistant),
        ],
    )
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    (store, identity)
}

fn wanted<'a>(identity: &'a Identity, nodes: &'a [String], idle_ms: i64) -> Wanted<'a> {
    Wanted {
        group: &identity.group_id,
        nodes,
        version: 1,
        model: "fixture/model",
        idle_ms,
    }
}

fn this_chat(identity: &Identity) -> ChatRef {
    ChatRef {
        node_id: identity.node_id.clone(),
        chat_id: "chat".into(),
    }
}

async fn fingerprint(store: &HistoryStore, identity: &Identity) -> String {
    sqlx::query_scalar("SELECT fingerprint FROM mash.chats WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_one(&store.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and restricted analytics reader"]
async fn postgres_background_offers_only_quiet_chats_without_current_notes_once_per_quiet_time() {
    let (store, identity) = store().await;
    let nodes = vec![identity.node_id.clone()];
    let hour = 3_600_000;
    let offered = |idle| {
        let store = &store;
        let nodes = &nodes;
        let identity = &identity;
        async move {
            store
                .background_candidates(&wanted(identity, nodes, idle), 10)
                .await
                .unwrap()
        }
    };
    assert_eq!(offered(hour).await, vec![this_chat(&identity)]);
    // Still being written to, it waits to go quiet.
    sqlx::query("UPDATE mash.chats SET updated_at=$3 WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .bind(runs::now())
        .execute(&store.pool)
        .await
        .unwrap();
    assert_eq!(offered(hour).await, vec![]);
    assert_eq!(
        store
            .background_backlog(&wanted(&identity, &nodes, hour))
            .await
            .unwrap(),
        (0, 1)
    );
    sqlx::query("UPDATE mash.chats SET updated_at=2000 WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&store.pool)
        .await
        .unwrap();
    // Left out by chat, agent or project, it is never offered, and
    // coverage counts its missing notes as excluded.
    for exclusion in [
        Exclusion {
            kind: ExclusionKind::Chat,
            node_id: identity.node_id.clone(),
            value: "chat".into(),
            label: None,
        },
        Exclusion {
            kind: ExclusionKind::Agent,
            node_id: String::new(),
            value: "codex".into(),
            label: None,
        },
    ] {
        store
            .change_exclusion(&identity.group_id, &exclusion, true)
            .await
            .unwrap();
        assert!(offered(hour).await.is_empty(), "{exclusion:?}");
        assert_eq!(
            rows(
                &store,
                &identity,
                "SELECT state FROM coverage WHERE field='annotations'"
            )
            .await,
            vec![vec![Scalar::Text("excluded".into())]]
        );
        let plan = store
            .annotation_plan(
                &identity.group_id,
                &[this_chat(&identity)],
                Annotator::ChatFacets,
                1,
                "fixture/model",
            )
            .await
            .unwrap();
        assert!(plan[0].excluded, "a run honours it too");
        store
            .change_exclusion(&identity.group_id, &exclusion, false)
            .await
            .unwrap();
    }
    assert_eq!(offered(hour).await.len(), 1);
    // Annotated for its content, it is not offered again; changed later,
    // it waits out its quiet time after the last annotation.
    let fingerprint = fingerprint(&store, &identity).await;
    let facts = facts();
    assert!(
        store
            .keep_annotation(&identity, kept(&fingerprint, Ok(&facts)))
            .await
            .unwrap()
    );
    assert_eq!(offered(hour).await, vec![]);
    sqlx::query("UPDATE mash.chats SET fingerprint='changed' WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .execute(&store.pool)
        .await
        .unwrap();
    assert!(offered(hour).await.is_empty(), "annotated within the hour");
    assert_eq!(offered(1).await.len(), 1);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
#[expect(clippy::too_many_lines, reason = "one scenario, step by step")]
async fn postgres_background_marks_become_failures_and_forget_takes_them() {
    let (store, identity) = store().await;
    let group = identity.group_id.clone();
    let chat = this_chat(&identity);
    assert!(
        store
            .mark_sending(&group, &chat, 1, "fixture/model", DIGEST, "run")
            .await
            .unwrap()
    );
    // Marked twice is one mark; a marked chat is not offered.
    assert!(
        !store
            .mark_sending(&group, &chat, 1, "fixture/model", DIGEST, "run")
            .await
            .unwrap()
    );
    let nodes = vec![identity.node_id.clone()];
    assert_eq!(
        store
            .background_candidates(&wanted(&identity, &nodes, 1), 10)
            .await
            .unwrap(),
        vec![]
    );
    assert_eq!(store.background_sending(&group).await.unwrap().len(), 1);
    // The service stopped with it marked: it is recorded as failed for that
    // content, so it is never offered again by itself.
    assert_eq!(store.recover_sending(&group).await.unwrap(), 1);
    assert_eq!(store.background_sending(&group).await.unwrap(), vec![]);
    let status: (String, String) = sqlx::query_as(
        "SELECT status,reason FROM mash.chat_annotations WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&group)
    .bind(&identity.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(status.0, "failed");
    assert!(status.1.contains("not sent again"));
    assert_eq!(
        store
            .background_candidates(&wanted(&identity, &nodes, 1), 10)
            .await
            .unwrap(),
        vec![]
    );
    // The person's pause is never replaced by the service's; a resume
    // clears either.
    store
        .pause_background(&group, Some((PausedBy::Person, None)))
        .await
        .unwrap();
    store
        .pause_background(&group, Some((PausedBy::Service, Some("rate limited"))))
        .await
        .unwrap();
    let decided = store.background_decided(&group).await.unwrap();
    assert_eq!(decided.paused.unwrap().by, PausedBy::Person);
    store.pause_background(&group, None).await.unwrap();
    assert!(
        store
            .background_decided(&group)
            .await
            .unwrap()
            .paused
            .is_none()
    );
    store
        .approve_background(&group, 2, "fixture/model", DIGEST)
        .await
        .unwrap();
    assert_eq!(
        store
            .background_decided(&group)
            .await
            .unwrap()
            .approved
            .unwrap()
            .annotator_version,
        2
    );
    // Forgetting the chat takes its exclusion and its mark with it.
    store
        .change_exclusion(
            &group,
            &Exclusion {
                kind: ExclusionKind::Chat,
                node_id: identity.node_id.clone(),
                value: "chat".into(),
                label: None,
            },
            true,
        )
        .await
        .unwrap();
    store
        .mark_sending(&group, &chat, 1, "fixture/model", DIGEST, "run2")
        .await
        .unwrap();
    store.forget(&identity, "chat").await.unwrap();
    assert_eq!(store.annotation_exclusions(&group).await.unwrap(), vec![]);
    assert_eq!(store.background_sending(&group).await.unwrap(), vec![]);
    // Forgotten, it can be neither marked nor kept.
    assert!(
        !store
            .mark_sending(&group, &chat, 1, "fixture/model", DIGEST, "run3")
            .await
            .unwrap()
    );
}

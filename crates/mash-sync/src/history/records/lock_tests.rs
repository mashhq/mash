//! A machine's records have a lock of their own: a save does not wait for
//! a long ingestion of its machine, and the writers that truly conflict
//! with a save (a forget of the chat it cites, a retirement) still exclude
//! it. `protocol/RecordLocks.tla` models the first two.
use super::queue_tests::{machine, store};
use super::review_tests::review;
use super::tests::{body, citation};
use super::{HistoryStore, Identity, records};
use crate::{
    history::tests::{chat, message},
    role::Role,
};
use records::review::{Action, Via};
use records::{Change, Expected, Mutation, Scope};
use std::time::{Duration, Instant};

fn create(operation: &str) -> Mutation {
    Mutation {
        operation_id: operation.into(),
        change: Change::Create {
            scope: Scope::Personal,
            body: body(operation),
            evidence: vec![citation("person")],
            on_duplicate: records::DuplicatePolicy::Report,
        },
    }
}

/// Whether `future` is still waiting after half a second.
async fn waits<F: std::future::Future>(future: std::pin::Pin<&mut F>) -> bool {
    tokio::time::timeout(Duration::from_millis(500), future)
        .await
        .is_err()
}

async fn forgotten(store: &HistoryStore, identity: &Identity, id: &str) -> bool {
    sqlx::query_scalar(
        "SELECT forgotten FROM mash.records WHERE group_id=$1 AND node_id=$2 AND id=$3",
    )
    .bind(&identity.group_id)
    .bind(&identity.node_id)
    .bind(id)
    .fetch_one(&store.pool)
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_record_save_does_not_wait_for_a_long_ingestion_of_its_machine() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    // An ingestion in progress, as a large source's commit holds it for
    // minutes: the machine lock, its counters moved and the cited chat
    // being rewritten. (Writing a chat ends by taking the group's lock for
    // its project lookup, which a record write takes too; ingestion does
    // that last, just before it commits.)
    let mut ingesting = store.write_bulk(&laptop).await.unwrap();
    sqlx::query("UPDATE mash.machines SET ingestion_sequence=ingestion_sequence+1,revision=revision+1 WHERE group_id=$1 AND node_id=$2")
        .bind(&laptop.group_id).bind(&laptop.node_id).execute(&mut *ingesting).await.unwrap();
    let mut write = crate::history::writing::begin_chat(&mut ingesting, &laptop, &chat())
        .await
        .unwrap()
        .unwrap();
    for message in [
        message("person", 0, Role::User),
        message("later", 1, Role::Assistant),
    ] {
        write
            .message(&mut ingesting, &laptop, &chat(), &message)
            .await
            .unwrap();
    }

    // Saving, revising, reviewing and forgetting a record all finish while
    // it holds the machine, citing the chat as it was committed.
    let started = Instant::now();
    let changes = async {
        let saved = store.mutate_record(&laptop, &create("saved")).await?;
        let expected = Expected {
            id: saved.record_id.clone(),
            revision: saved.revision,
        };
        let revise = Mutation {
            operation_id: "revised".into(),
            change: Change::Revise {
                scope: None,
                expected: expected.clone(),
                body: body("revised"),
                evidence: vec![citation("person")],
            },
        };
        let revised = store.mutate_record(&laptop, &revise).await?;
        let expected = Expected {
            revision: revised.revision,
            ..expected
        };
        let holds = records::review::Request {
            via: Via::Agent,
            evidence: vec![citation("person")],
            ..review(&laptop, &expected, Action::StillHolds, "holds")
        };
        store.review_record(&laptop, &holds).await?;
        let other = store.mutate_record(&laptop, &create("other")).await?;
        let forget = Mutation {
            operation_id: "forget".into(),
            change: Change::Forget {
                expected: Expected {
                    id: other.record_id.clone(),
                    revision: other.revision,
                },
            },
        };
        store.mutate_record(&laptop, &forget).await?;
        Ok::<_, crate::AppError>(other.record_id)
    };
    let other = tokio::time::timeout(Duration::from_secs(10), changes)
        .await
        .expect("a record change waited for the machine's ingestion")
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert!(forgotten(&store, &laptop, &other).await);
    ingesting.commit().await.unwrap();
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_chat_forget_waits_for_a_record_write_and_removes_what_it_saved() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    // A save that has verified its evidence and written its record, not
    // yet committed.
    let mut saving = store.write_records(&laptop).await.unwrap();
    let saved = super::changes::apply(
        &mut saving,
        &laptop,
        &create("saved"),
        super::now().unwrap(),
    )
    .await
    .unwrap();
    let forget = store.forget(&laptop, "chat");
    tokio::pin!(forget);
    assert!(
        waits(forget.as_mut()).await,
        "a forget of the cited chat did not wait for the save"
    );
    saving.commit().await.unwrap();
    assert!(forget.await.unwrap().forgotten);
    // The forget saw the committed record and removed it with the chat.
    assert!(forgotten(&store, &laptop, &saved.record_id).await);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_record_write_waits_for_a_chat_forget_and_finds_the_chat_gone() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let theirs = super::queue_tests::save(
        &store,
        &desktop,
        "theirs",
        super::queue_tests::candidate("Retry three times"),
    )
    .await;
    // A forget of the laptop's chat holding both its locks, its chat
    // already deleted.
    let mut forgetting = store.write_both(&laptop).await.unwrap();
    sqlx::query("DELETE FROM mash.chats WHERE group_id=$1 AND node_id=$2 AND id='chat'")
        .bind(&laptop.group_id)
        .bind(&laptop.node_id)
        .execute(&mut *forgetting)
        .await
        .unwrap();
    // A save citing that chat, and the laptop's agent reviewing the
    // desktop's record citing it, each wait for the forget.
    let saved = create("saved");
    let save = store.mutate_record(&laptop, &saved);
    let kept = records::review::Request {
        via: Via::Agent,
        evidence: vec![citation("person")],
        ..review(&desktop, &theirs, Action::Keep, "kept")
    };
    let reviewed = store.review_record(&laptop, &kept);
    tokio::pin!(save);
    tokio::pin!(reviewed);
    assert!(
        waits(save.as_mut()).await,
        "a save did not wait for the forget"
    );
    assert!(
        waits(reviewed.as_mut()).await,
        "a review citing the reviewer's chat did not wait for its forget"
    );
    forgetting.commit().await.unwrap();
    // Each then reads the chat as committed: gone, so neither cites it.
    let refused = save.await.unwrap_err().error.message;
    assert!(refused.contains("message"), "{refused}");
    let refused = reviewed.await.unwrap_err().error.message;
    assert!(refused.contains("message"), "{refused}");
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_retirement_waits_for_a_record_write_of_its_machine() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let mut saving = store.write_records(&laptop).await.unwrap();
    super::changes::apply(
        &mut saving,
        &laptop,
        &create("saved"),
        super::now().unwrap(),
    )
    .await
    .unwrap();
    let retire = store.retire(&laptop);
    tokio::pin!(retire);
    assert!(
        waits(retire.as_mut()).await,
        "a retirement did not wait for a record write"
    );
    saving.commit().await.unwrap();
    retire.await.unwrap();
    let records: i64 =
        sqlx::query_scalar("SELECT count(*) FROM mash.records WHERE group_id=$1 AND node_id=$2")
            .bind(&laptop.group_id)
            .bind(&laptop.node_id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
    assert_eq!(records, 0);
    // The machine is admitted again with record state of its own.
    let revision: i64 = sqlx::query_scalar(
        "SELECT revision FROM mash.record_state WHERE group_id=$1 AND node_id=$2",
    )
    .bind(&laptop.group_id)
    .bind(&laptop.node_id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(revision, 0);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_a_record_save_still_waits_for_another_record_writer_of_its_machine() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let held = store.write_records(&laptop).await.unwrap();
    let saved = create("saved");
    let save = store.mutate_record(&laptop, &saved);
    tokio::pin!(save);
    assert!(
        waits(save.as_mut()).await,
        "two record writers did not serialize"
    );
    held.commit().await.unwrap();
    save.await.unwrap();
}

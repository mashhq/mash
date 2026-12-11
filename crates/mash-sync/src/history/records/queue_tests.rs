//! The "Needs you" queue: which records it holds and why, across the group's
//! machines, and what its revision names.
use super::tests::{body, citation};
use super::{HistoryStore, Identity, records};
use crate::{
    history::tests::{chat, message},
    role::Role,
    shared::protocol::MessageRecord,
};
use records::queue::{Reason, Request, Response};
use records::{
    AssertionRelation, Body, Change, Details, Expected, Mutation, NoteState, PreferenceState,
    Receipt, Review, Scope,
};

async fn store() -> HistoryStore {
    HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
        .await
        .unwrap()
}

/// A machine in `group` with one chat holding the person's `message`.
async fn machine(store: &HistoryStore, group: &str, node: &str) -> Identity {
    let identity = Identity {
        group_id: group.into(),
        node_id: node.into(),
        generation: String::new(),
        dimensions: 384,
    };
    store.admit(&identity).await.unwrap();
    write(store, &identity, message("person", 0, Role::User)).await;
    identity
}

async fn write(store: &HistoryStore, identity: &Identity, message: MessageRecord) {
    let mut transaction = store.write(identity).await.unwrap();
    crate::history::replace_chat(&mut transaction, identity, &chat(), &[message])
        .await
        .unwrap();
    transaction.commit().await.unwrap();
}

async fn change(store: &HistoryStore, identity: &Identity, id: &str, change: Change) -> Receipt {
    let mutation = Mutation {
        operation_id: id.into(),
        change,
    };
    store.mutate_record(identity, &mutation).await.unwrap()
}

async fn save(store: &HistoryStore, identity: &Identity, id: &str, body: Body) -> Expected {
    let create = Change::Create {
        scope: Scope::Personal,
        body,
        evidence: vec![citation("person")],
        on_duplicate: records::DuplicatePolicy::Report,
    };
    let receipt = change(store, identity, id, create).await;
    Expected {
        id: receipt.record_id,
        revision: receipt.revision,
    }
}

fn candidate(statement: &str) -> Body {
    Body {
        review: Review::Candidate,
        details: Details::Preference {
            state: PreferenceState::Active,
            conditions: Vec::new(),
        },
        ..body(statement)
    }
}

async fn queue(store: &HistoryStore, identity: &Identity) -> Response {
    store
        .record_queue(identity, &Request::default())
        .await
        .unwrap()
}

/// Each item as its reason and its records' statements.
fn items(response: &Response) -> Vec<(Reason, Vec<String>)> {
    let statements = |item: &records::queue::Item| {
        let mut statements: Vec<String> = item
            .records
            .iter()
            .map(|entry| entry.record.revisions[0].body.statement.clone())
            .collect();
        statements.sort();
        statements
    };
    let items = response.items.iter();
    items.map(|item| (item.reason, statements(item))).collect()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_queue_names_each_reason_across_the_groups_machines() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let elsewhere = machine(&store, &crate::history::token().unwrap(), "laptop").await;

    // A settled record with its source intact needs nobody.
    save(&store, &laptop, "settled", body("Answer briefly")).await;
    assert_eq!(queue(&store, &laptop).await.total, 0);

    let cached = save(&store, &laptop, "cached", body("Cache for ten minutes")).await;
    let fresh = save(&store, &laptop, "fresh", body("Never cache")).await;
    let link = Change::Link {
        expected: cached.clone(),
        target: fresh.clone(),
        relation: AssertionRelation::Contradicts,
    };
    change(&store, &laptop, "link", link).await;
    let unsure = save(&store, &laptop, "unsure", candidate("Retry three times")).await;
    // The desktop's record quotes a message that is then rewritten.
    save(&store, &desktop, "quoted", body("Cap requests at 100")).await;
    let rewritten = MessageRecord {
        content: "something else".into(),
        projection: "something else".into(),
        ..message("person", 0, Role::User)
    };
    write(&store, &desktop, rewritten).await;

    // Either machine reads the same queue: conflicts, then unconfirmed, then
    // changed sources.
    let found = queue(&store, &desktop).await;
    let expected = vec![
        (
            Reason::Conflict,
            vec!["Cache for ten minutes".to_owned(), "Never cache".to_owned()],
        ),
        (Reason::Unconfirmed, vec!["Retry three times".to_owned()]),
        (
            Reason::SourceChanged,
            vec!["Cap requests at 100".to_owned()],
        ),
    ];
    assert_eq!(items(&found), expected);
    assert_eq!((found.total, found.scan_limited), (3, false));
    let other = queue(&store, &laptop).await;
    assert_eq!(items(&other), expected);
    assert_eq!(other.queue_revision, found.queue_revision);
    // Each record names its machine, its agent and since when it has held.
    let changed = &found.items[2].records[0];
    assert_eq!(changed.record.node_id.as_deref(), Some("desktop"));
    assert_eq!(changed.agent, Some(crate::provider::Provider::Codex));
    let unconfirmed = &found.items[1].records[0];
    assert_eq!(unconfirmed.record.node_id.as_deref(), Some("laptop"));
    assert_eq!(unconfirmed.valid_from, Some(1000));
    assert!(found.items.iter().all(|item| item.since > 0));
    // Another group's queue is its own.
    assert_eq!(queue(&store, &elsewhere).await.total, 0);

    // A count carries no records but names the same queue.
    let request = Request { count_only: true };
    let count = store.record_queue(&laptop, &request).await.unwrap();
    assert!(count.items.is_empty());
    assert_eq!(
        (count.total, &count.queue_revision),
        (3, &found.queue_revision)
    );

    // A new revision of a queued record changes the queue's revision even
    // though the same items remain.
    let revise = Change::Revise {
        expected: unsure.clone(),
        body: candidate("Retry three times, then alert"),
        evidence: vec![citation("person")],
    };
    change(&store, &laptop, "revise", revise).await;
    let revised = queue(&store, &laptop).await;
    assert_eq!(revised.total, 3);
    assert_ne!(revised.queue_revision, found.queue_revision);

    // Withdrawing one side ends the conflict; neither record stays queued.
    let withdraw = Change::Revise {
        expected: fresh,
        body: Body {
            details: Details::Note {
                state: NoteState::Withdrawn,
            },
            ..body("Never cache")
        },
        evidence: vec![citation("person")],
    };
    change(&store, &laptop, "withdraw", withdraw).await;
    // Forgetting a record takes it out too.
    let forget = Change::Forget {
        expected: Expected {
            revision: unsure.revision + 1,
            ..unsure
        },
    };
    change(&store, &laptop, "forget", forget).await;
    let left = queue(&store, &laptop).await;
    assert_eq!(
        items(&left),
        [(
            Reason::SourceChanged,
            vec!["Cap requests at 100".to_owned()]
        )]
    );
    assert_ne!(left.queue_revision, revised.queue_revision);
}

/// The read signal that tells an unasked record (the `memory_reads` view over
/// the usage log) is not in this schema, so the queue never gives that reason
/// or the suggested conflicts of a later step, however old a record is.
#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_queue_gives_no_reason_it_cannot_tell() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    save(&store, &laptop, "old", body("Use pnpm")).await;
    sqlx::query("UPDATE mash.record_revisions SET recorded_at=recorded_at-200*86400000::bigint WHERE group_id=$1")
        .bind(&group)
        .execute(&store.pool)
        .await
        .unwrap();
    save(&store, &laptop, "unsure", candidate("Retry three times")).await;
    let found = queue(&store, &laptop).await;
    assert_eq!(
        items(&found),
        [(Reason::Unconfirmed, vec!["Retry three times".to_owned()])]
    );
}

#[test]
fn every_reason_keeps_its_wire_name() {
    let reasons = [
        Reason::Conflict,
        Reason::MayConflict,
        Reason::Unconfirmed,
        Reason::SourceChanged,
        Reason::Unasked90Days,
    ];
    let names: Vec<String> = reasons
        .iter()
        .map(|reason| {
            serde_json::to_value(reason)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(
        names,
        [
            "conflict",
            "may_conflict",
            "unconfirmed",
            "source_changed",
            "unasked_90_days"
        ]
    );
    assert!(
        reasons
            .iter()
            .zip(&names)
            .all(|(reason, name)| reason.name() == name)
    );
}

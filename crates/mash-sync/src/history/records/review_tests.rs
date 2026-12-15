//! The person's reviews: what each decides, what is refused, and how a
//! review written from one machine meets the owner's own changes.
use super::queue_tests::{candidate, change, items, machine, queue, save, store};
use super::tests::{body, citation};
use super::{HistoryStore, Identity, records};
use crate::{history::tests::message, role::Role, shared::protocol::MessageRecord};
use records::queue::Reason;
use records::review::{Action, Request, Target, Via};
use records::{AssertionRelation, Change, Expected, Get, Receipt, Review};

mod forgets;
mod generated;
mod pairs;

pub(super) fn review(
    node: &Identity,
    expected: &Expected,
    action: Action,
    operation: &str,
) -> Request {
    Request {
        operation_id: operation.into(),
        record: Target {
            node_id: Some(node.node_id.clone()),
            id: expected.id.clone(),
            revision: expected.revision,
        },
        action,
        related: None,
        via: Via::Dashboard,
        evidence: Vec::new(),
    }
}

/// The other record of a pair, on the reviewed record's machine.
fn other(expected: &Expected) -> Target {
    Target {
        node_id: None,
        id: expected.id.clone(),
        revision: expected.revision,
    }
}

async fn read(store: &HistoryStore, owner: &Identity, id: &str) -> records::Record {
    let get = Get {
        id: id.into(),
        ..Default::default()
    };
    store.get_record(owner, &get).await.unwrap()
}

async fn refused(store: &HistoryStore, reviewer: &Identity, request: &Request) -> String {
    let error = store.review_record(reviewer, request).await.unwrap_err();
    error.error.message
}

async fn reviews(store: &HistoryStore, group: &str) -> Vec<(String, String, i64)> {
    sqlx::query_as("SELECT d.action,v.body->>'statement',d.revision FROM mash.record_reviews d JOIN mash.record_revisions v USING(group_id,node_id,record_id,revision) WHERE d.group_id=$1 ORDER BY 2,1")
        .bind(group).fetch_all(&store.pool).await.unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one sequence follows a record through keep, withdraw, the owner's revision and each refusal"
)]
async fn postgres_review_from_another_machine_decides_how_a_record_reads() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let unsure = save(&store, &laptop, "unsure", candidate("Retry three times")).await;
    let settled = save(&store, &laptop, "settled", body("Answer briefly")).await;
    let before = queue(&store, &desktop).await;
    assert_eq!(
        items(&before),
        [(Reason::Unconfirmed, vec!["Retry three times".to_owned()])]
    );
    // The queue says which reviews the service takes without a citation.
    assert_eq!(
        before.items[0].records[0].actions,
        [Action::Keep, Action::Withdraw]
    );

    // The desktop keeps the laptop's candidate: it reads as established on
    // every machine, leaves the queue, and the owner's revision is untouched.
    let keep = review(&laptop, &unsure, Action::Keep, "keep");
    let receipt = store.review_record(&desktop, &keep).await.unwrap();
    assert_eq!((receipt.revision, receipt.reused), (1, false));
    let kept = read(&store, &laptop, &unsure.id).await;
    assert_eq!(kept.current_revision, 1);
    assert_eq!(kept.revisions[0].body.review, Review::Established);
    assert_eq!(
        (kept.reviews[0].action, kept.reviews[0].via),
        (Action::Keep, Via::Dashboard)
    );
    assert_eq!(kept.reviews[0].reviewer_node, "desktop");
    let stored: String = sqlx::query_scalar(
        "SELECT body->>'review' FROM mash.record_revisions WHERE group_id=$1 AND record_id=$2",
    )
    .bind(&group)
    .bind(&unsure.id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(stored, "candidate");
    let after = queue(&store, &laptop).await;
    assert_eq!(after.total, 0);
    assert_ne!(after.queue_revision, before.queue_revision);
    // A list filtered to established records now holds it.
    let list = records::List {
        shared: true,
        review: Some(Review::Established),
        ..Default::default()
    };
    let page = store.list_records(&desktop, &list).await.unwrap();
    assert_eq!(page.records.len(), 2);

    // Keeping it again, or marking a candidate as still holding, is refused.
    let again = review(&laptop, &unsure, Action::Keep, "keep-again");
    assert!(
        refused(&store, &desktop, &again)
            .await
            .contains("only a candidate")
    );

    // Withdrawn by review: out of the default list and recall, ended at the
    // review's time, and still the owner's revision 1.
    let withdraw = review(&laptop, &settled, Action::Withdraw, "withdraw");
    store.review_record(&desktop, &withdraw).await.unwrap();
    let gone = read(&store, &laptop, &settled.id).await;
    assert!(super::validity::ended(&gone.revisions[0].body.details));
    assert_eq!(gone.valid_until, Some(gone.reviews[0].reviewed_at));
    let live = records::List {
        shared: true,
        ..Default::default()
    };
    let page = store.list_records(&laptop, &live).await.unwrap();
    let statements: Vec<&str> = page
        .records
        .iter()
        .map(|record| record.revisions[0].body.statement.as_str())
        .collect();
    assert_eq!(statements, ["Retry three times"]);
    let recall = records::recall::Request {
        scope: records::Scope::Personal,
        query: None,
        file: None,
        include_personal: false,
        limit: None,
        byte_budget: None,
        include_review: false,
        machines: records::recall::Machines::default(),
        format: records::recall::Format::default(),
    };
    let policy = crate::redaction::Policy::ON;
    let recalled = store
        .recall_records(&desktop, &recall, policy)
        .await
        .unwrap();
    let statements: Vec<&str> = recalled
        .records
        .iter()
        .map(|item| item.body.statement.as_str())
        .collect();
    assert_eq!(statements, ["Retry three times"]);
    let twice = review(&laptop, &settled, Action::Withdraw, "withdraw-twice");
    assert!(refused(&store, &laptop, &twice).await.contains("already"));

    // The owner's next revision is the later word: the review stops applying.
    let revise = Change::Revise {
        scope: None,
        expected: settled.clone(),
        body: body("Answer briefly, with the reason"),
        evidence: vec![citation("person")],
    };
    change(&store, &laptop, "revise", revise).await;
    let revised = read(&store, &laptop, &settled.id).await;
    assert_eq!(revised.reviews, Vec::new());
    assert!(revised.revisions[0].body.details.current());
    assert_eq!(revised.valid_until, None);
    // A review of the revision the record moved past is refused.
    let stale = review(&laptop, &settled, Action::StillHolds, "stale");
    assert!(
        refused(&store, &desktop, &stale)
            .await
            .contains("revision changed")
    );
    // A machine outside the group, and a record that is not there.
    let stranger = machine(&store, &crate::history::token().unwrap(), "laptop").await;
    assert!(
        refused(&store, &stranger, &keep)
            .await
            .contains("does not exist")
    );
    let mut nowhere = review(&laptop, &unsure, Action::Withdraw, "nowhere");
    nowhere.record.node_id = Some("absent".into());
    assert!(
        refused(&store, &desktop, &nowhere)
            .await
            .contains("not in this group")
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_review_receipts_replay_and_a_changed_request_conflicts() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let record = save(&store, &laptop, "note", body("Staging resets on Mondays")).await;
    let holds = review(&laptop, &record, Action::StillHolds, "holds");
    let (left, right) = tokio::join!(
        store.review_record(&desktop, &holds),
        store.review_record(&desktop, &holds)
    );
    assert_eq!(left.unwrap().revision, right.unwrap().revision);
    assert_eq!(reviews(&store, &group).await.len(), 1);
    // The receipt answers after the owner has moved on, without a new review.
    let revise = Change::Revise {
        scope: None,
        expected: record.clone(),
        body: body("Staging resets on Tuesdays"),
        evidence: vec![citation("person")],
    };
    change(&store, &laptop, "revise", revise).await;
    let replay = store.review_record(&desktop, &holds).await.unwrap();
    assert_eq!(replay.revision, 1);
    // The same operation ID for another decision is a conflict.
    let other = review(&laptop, &record, Action::Withdraw, "holds");
    assert!(
        refused(&store, &desktop, &other)
            .await
            .contains("already used")
    );
    // Each review moved the owner's record revision, as its own changes do.
    let revision: i64 = sqlx::query_scalar(
        "SELECT revision FROM mash.record_state WHERE group_id=$1 AND node_id='laptop'",
    )
    .bind(&group)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(revision, 3);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_review_races_the_owners_revision_and_one_of_them_is_current() {
    let store = store().await;
    for round in 0..8 {
        let group = crate::history::token().unwrap();
        let laptop = machine(&store, &group, "laptop").await;
        let desktop = machine(&store, &group, "desktop").await;
        let record = save(&store, &laptop, "note", body("Cache for ten minutes")).await;
        let withdraw = review(&laptop, &record, Action::Withdraw, "withdraw");
        let revise = records::Mutation {
            operation_id: format!("revise-{round}"),
            change: Change::Revise {
                scope: None,
                expected: record.clone(),
                body: body("Cache for five minutes"),
                evidence: vec![citation("person")],
            },
        };
        let (reviewed, revised) = tokio::join!(
            store.review_record(&desktop, &withdraw),
            store.mutate_record(&laptop, &revise)
        );
        // The owner's revision always lands: a review never blocks it.
        assert_eq!(revised.unwrap().revision, 2);
        let now = read(&store, &laptop, &record.id).await;
        assert_eq!(now.current_revision, 2);
        // Whichever order they took, the review is of revision 1 or was
        // refused, and the record reads as its owner last wrote it.
        assert_eq!(now.reviews, Vec::new());
        assert!(now.revisions[0].body.details.current());
        let written = reviews(&store, &group).await;
        match reviewed {
            Ok(receipt) => {
                assert_eq!(receipt.revision, 1);
                assert_eq!(written.len(), 1);
                assert_eq!(written[0].2, 1);
            }
            Err(error) => {
                assert!(error.error.message.contains("revision changed"));
                assert_eq!(written, Vec::new());
            }
        }
    }
}

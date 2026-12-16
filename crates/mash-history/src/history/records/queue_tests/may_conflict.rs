//! Possible conflicts: which pairs the queue suggests, and how the person
//! settles a pair that spans two machines; `saved.rs` has what a save is
//! told. Nothing here is ever linked by Mash.
use super::{change, items, machine, queue, save, store};
use crate::history::records::tests::{body, citation};
use crate::history::records::{HistoryStore, Identity, records};
use records::queue::Reason;
use records::review::{Action, Request, Target, Via};
use records::{Body, Change, DuplicatePolicy, Expected, Mutation, Receipt, Scope};

mod renamed;
mod saved;

const PORT: &str = "The dev API listens on port 8790";
const OTHER_PORT: &str = "The dev API listens on port 8791";

async fn create(
    store: &HistoryStore,
    identity: &Identity,
    operation: &str,
    scope: Scope,
    body: Body,
) -> Receipt {
    let create = Change::Create {
        scope,
        body,
        evidence: vec![citation("person")],
        on_duplicate: DuplicatePolicy::Report,
    };
    change(store, identity, operation, create).await
}

fn expected(receipt: &Receipt) -> Expected {
    Expected {
        id: receipt.record_id.clone(),
        revision: receipt.revision,
    }
}

fn pair(
    record: (&Identity, &Expected),
    other: (&Identity, &Expected),
    action: Action,
    operation: &str,
) -> Request {
    let target = |(machine, expected): (&Identity, &Expected)| Target {
        node_id: Some(machine.node_id.clone()),
        id: expected.id.clone(),
        revision: expected.revision,
    };
    Request {
        operation_id: operation.into(),
        record: target(record),
        action,
        related: Some(target(other)),
        via: Via::Dashboard,
        evidence: Vec::new(),
    }
}

/// How many links of any kind the group holds: suggestions write none.
async fn links(store: &HistoryStore, group: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM mash.record_links WHERE group_id=$1")
        .bind(group)
        .fetch_one(&store.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
#[expect(
    clippy::too_many_lines,
    reason = "one sequence follows a suggested pair through both hold, a revision and this one holds"
)]
async fn postgres_queue_suggests_a_pair_across_machines_until_the_person_settles_it() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    let phone = machine(&store, &group, "phone").await;
    let tabs = save(
        &store,
        &laptop,
        "tabs",
        body("Use tabs for indentation in the dashboard"),
    )
    .await;
    let spaces = save(
        &store,
        &desktop,
        "spaces",
        body("Use spaces for indentation in the dashboard"),
    )
    .await;
    // Unrelated and agreeing records stay out.
    save(&store, &laptop, "brief", body("Answer briefly")).await;
    save(
        &store,
        &desktop,
        "dashboard",
        body("Use tabs for indentation in the dashboard and the website"),
    )
    .await;

    let found = queue(&store, &phone).await;
    assert_eq!(
        items(&found),
        [(
            Reason::MayConflict,
            vec![
                "Use spaces for indentation in the dashboard".to_owned(),
                "Use tabs for indentation in the dashboard".to_owned(),
            ]
        )]
    );
    let item = &found.items[0];
    let mut machines: Vec<_> = item
        .records
        .iter()
        .map(|entry| entry.record.node_id.clone())
        .collect();
    machines.sort();
    assert_eq!(
        machines,
        [Some("desktop".to_owned()), Some("laptop".to_owned())]
    );
    assert!(
        item.records
            .iter()
            .all(|entry| entry.actions == [Action::Holds, Action::BothHold])
    );
    // Reading the queue changes nothing.
    assert_eq!(
        queue(&store, &phone).await.queue_revision,
        found.queue_revision
    );
    assert_eq!(links(&store, &group).await, 0);

    // "Both hold", from a third machine: the pair is not suggested again,
    // and each record names the other's machine.
    let both = pair(
        (&laptop, &tabs),
        (&desktop, &spaces),
        Action::BothHold,
        "both",
    );
    store.review_record(&phone, &both).await.unwrap();
    assert_eq!(queue(&store, &phone).await.total, 0);
    let read = |owner: &Identity, id: &str| {
        let get = records::Get {
            id: id.into(),
            ..Default::default()
        };
        let owner = owner.clone();
        let store = &store;
        async move { store.get_record(&owner, &get).await.unwrap() }
    };
    let reviewed = read(&laptop, &tabs.id).await;
    assert_eq!(reviewed.reviews[0].related_node.as_deref(), Some("desktop"));
    assert_eq!(
        reviewed.reviews[0].related_id.as_deref(),
        Some(spaces.id.as_str())
    );
    assert!(!reviewed.conflicted);
    let reviewed = read(&desktop, &spaces.id).await;
    assert_eq!(reviewed.reviews[0].related_node.as_deref(), Some("laptop"));
    // An archive of the laptop carries the other record's machine to the
    // machine it is restored on.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("laptop.ndjson");
    let manifest = store.export_archive(&laptop, &path).await.unwrap();
    let restored = Identity {
        group_id: crate::history::token().unwrap(),
        node_id: "restored".into(),
        ..laptop.clone()
    };
    store.admit(&restored).await.unwrap();
    let import = crate::shared::protocol::archive::Import {
        operation_id: "restore".into(),
        digest: manifest.digest,
    };
    store
        .import_archive(&restored, &import, &path)
        .await
        .unwrap();
    let copy = read(&restored, &tabs.id).await;
    assert_eq!(copy.reviews[0].related_node.as_deref(), Some("desktop"));

    // Until one of them changes.
    let revise = Change::Revise {
        scope: None,
        expected: spaces.clone(),
        body: body("Use spaces for indentation in the dashboard."),
        evidence: vec![citation("person")],
    };
    let revised = change(&store, &desktop, "revise", revise).await;
    let spaces = expected(&revised);
    assert_eq!(
        queue(&store, &phone).await.items[0].reason,
        Reason::MayConflict
    );

    // A pair the queue does not suggest is refused.
    let brief = save(
        &store,
        &desktop,
        "unrelated",
        body("Never answer at length about tests"),
    )
    .await;
    let refused = pair((&laptop, &tabs), (&desktop, &brief), Action::Holds, "wrong");
    let error = store.review_record(&phone, &refused).await.unwrap_err();
    assert!(error.error.message.contains("neither linked"), "{error:?}");

    // "This one holds" across machines: the other reads as withdrawn on its
    // own machine, and both machines' records answer the change.
    let holds = pair(
        (&laptop, &tabs),
        (&desktop, &spaces),
        Action::Holds,
        "holds",
    );
    let receipt = store.review_record(&phone, &holds).await.unwrap();
    assert_eq!(receipt.related_node.as_deref(), Some("desktop"));
    assert_eq!(receipt.related.unwrap().id, spaces.id);
    let lost = read(&desktop, &spaces.id).await;
    assert!(!lost.revisions[0].body.details.current());
    assert_eq!(lost.reviews[0].action, Action::Withdraw);
    assert_eq!(lost.reviews[0].related_node.as_deref(), Some("laptop"));
    assert_eq!(queue(&store, &phone).await.total, 0);
    assert_eq!(links(&store, &group).await, 0);

    // Forgetting the record that held removes every review naming it, on
    // the other machine too, and the other record reads as it was saved.
    let forget = Change::Forget {
        expected: tabs.clone(),
    };
    change(&store, &laptop, "forget", forget).await;
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mash.record_reviews WHERE group_id=$1 AND related_id=$2",
    )
    .bind(&group)
    .bind(&tabs.id)
    .fetch_one(&store.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    assert!(
        read(&desktop, &spaces.id).await.revisions[0]
            .body
            .details
            .current()
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_queue_compares_a_bounded_scan_and_says_when_more_exist() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    // The pair is saved first, so the 256 newer records push it out.
    save(
        &store,
        &laptop,
        "tabs",
        body("Use tabs for indentation in the dashboard"),
    )
    .await;
    save(
        &store,
        &desktop,
        "spaces",
        body("Use spaces for indentation in the dashboard"),
    )
    .await;
    assert_eq!(queue(&store, &laptop).await.total, 1);
    for n in 0..256 {
        let mutation = Mutation {
            operation_id: format!("filler {n}"),
            change: Change::Create {
                scope: Scope::Personal,
                body: body(&format!("Rule{n} applies{n}")),
                evidence: vec![citation("person")],
                on_duplicate: DuplicatePolicy::Report,
            },
        };
        store.mutate_record(&laptop, &mutation).await.unwrap();
    }
    let found = queue(&store, &laptop).await;
    assert!(found.scan_limited);
    assert_eq!(found.total, 0);
}

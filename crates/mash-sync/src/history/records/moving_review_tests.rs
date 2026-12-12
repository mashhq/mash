//! A move of another machine's records against a disposable PostgreSQL: it
//! is written under that machine's lock as the person's reviews are, and the
//! reviews a record had still decide how it reads once it has moved.
use super::queue_tests::{candidate, change, machine, queue, save, store};
use super::tests::body;
use super::{HistoryStore, Identity, records};
use records::review::{Action, Request as Review, Target, Via};
use records::{AssertionRelation, Change, Expected, Scope};

fn review(
    owner: &Identity,
    record: &Expected,
    action: Action,
    related: Option<&Expected>,
) -> Review {
    Review {
        operation_id: format!("{}-{}", action.name(), record.id),
        record: Target {
            node_id: Some(owner.node_id.clone()),
            id: record.id.clone(),
            revision: record.revision,
        },
        action,
        related: related.map(|other| Target {
            node_id: None,
            id: other.id.clone(),
            revision: other.revision,
        }),
        via: Via::Dashboard,
        evidence: Vec::new(),
    }
}

async fn changes(store: &HistoryStore, identity: &Identity) -> i64 {
    sqlx::query_scalar("SELECT record_revision FROM mash.machines WHERE group_id=$1 AND node_id=$2")
        .bind(&identity.group_id)
        .bind(&identity.node_id)
        .fetch_one(&store.pool)
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
async fn postgres_records_move_of_another_machines_records_keeps_the_persons_reviews() {
    let store = store().await;
    let group = crate::history::token().unwrap();
    let laptop = machine(&store, &group, "laptop").await;
    let desktop = machine(&store, &group, "desktop").await;
    // On the laptop: a candidate the person kept, and a contradiction they
    // said both hold, each decided from the desktop.
    let unsure = save(&store, &laptop, "unsure", candidate("Retry three times")).await;
    let cached = save(&store, &laptop, "cached", body("Cache for ten minutes")).await;
    let fresh = save(&store, &laptop, "fresh", body("Never cache")).await;
    let link = Change::Link {
        expected: cached.clone(),
        target: fresh.clone(),
        relation: AssertionRelation::Contradicts,
    };
    change(&store, &laptop, "link", link).await;
    for request in [
        review(&laptop, &unsure, Action::Keep, None),
        review(&laptop, &cached, Action::BothHold, Some(&fresh)),
    ] {
        store.review_record(&desktop, &request).await.unwrap();
    }
    assert_eq!(queue(&store, &desktop).await.total, 0);
    let before = changes(&store, &laptop).await;

    // The desktop files the person's notes under a project: the laptop's
    // move too, each to a revision the laptop owns.
    let to = Scope::Repository {
        identity: "github.com/sam/atlas".into(),
    };
    let mut request = records::moving::Request {
        ids: Vec::new(),
        from: Some(Scope::Personal),
        kind: None,
        after: None,
        before: None,
        to: to.clone(),
        confirm: None,
    };
    let preview = store.move_records(&desktop, &request).await.unwrap();
    assert_eq!(preview.records.len(), 3);
    assert!(
        preview
            .records
            .iter()
            .all(|record| record.node_id == "laptop")
    );
    request.confirm = Some(preview.revision);
    assert!(store.move_records(&desktop, &request).await.unwrap().moved);
    assert!(changes(&store, &laptop).await > before);

    let get = |id: &str| records::Get {
        id: id.into(),
        ..Default::default()
    };
    let kept = store.get_record(&laptop, &get(&unsure.id)).await.unwrap();
    assert_eq!((kept.scope.clone(), kept.current_revision), (to.clone(), 2));
    assert_eq!(kept.revisions[0].body.review, records::Review::Established);
    assert_eq!(kept.reviews[0].action, Action::Keep);
    assert_eq!(kept.reviews[0].reviewer_node, "desktop");
    // The settled pair stays settled, and nothing new needs the person.
    assert_eq!(queue(&store, &desktop).await.total, 0);
    let pair: Vec<(String, i64, Option<i64>)> = sqlx::query_as("SELECT record_id,revision,related_revision FROM mash.record_reviews WHERE group_id=$1 AND action='both_hold' ORDER BY revision,record_id")
        .bind(&group).fetch_all(&store.pool).await.unwrap();
    assert_eq!(pair.last().map(|row| (row.1, row.2)), Some((2, Some(2))));
}

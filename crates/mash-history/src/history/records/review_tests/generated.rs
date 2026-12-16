//! Generated interleavings of an owner's changes, another machine's reviews
//! and forgets, checked against a model of how each record should read that
//! knows nothing of how reviews are stored or applied.
use super::{Action, Expected, Review, body, candidate, citation, machine, review, store};
use super::{Change, records};
use proptest::prelude::*;
use std::collections::BTreeSet;

#[derive(Debug, Clone)]
enum Operation {
    Save {
        candidate: bool,
    },
    Revise(usize),
    /// A review of the record's current revision, or of one it is not at.
    Review(usize, Action, bool),
    Forget(usize),
}

fn operation() -> impl Strategy<Value = Operation> {
    let action = prop_oneof![
        Just(Action::Keep),
        Just(Action::Withdraw),
        Just(Action::StillHolds)
    ];
    prop_oneof![
        3 => any::<bool>().prop_map(|candidate| Operation::Save { candidate }),
        2 => (0..6usize).prop_map(Operation::Revise),
        6 => (0..6usize, action, prop::bool::weighted(0.2))
            .prop_map(|(record, action, stale)| Operation::Review(record, action, stale)),
        1 => (0..6usize).prop_map(Operation::Forget),
    ]
}

/// A record as the model sees it: what its owner wrote, and the reviews of
/// its current revision.
struct Saved {
    node: usize,
    id: String,
    revision: i64,
    candidate: bool,
    reviews: BTreeSet<&'static str>,
    forgotten: bool,
}

impl Saved {
    fn established(&self) -> bool {
        !self.candidate || self.reviews.contains("keep")
    }

    fn withdrawn(&self) -> bool {
        self.reviews.contains("withdraw")
    }

    /// Whether the service should take this review of the current revision.
    fn takes(&self, action: Action) -> bool {
        match action {
            Action::Keep => !self.established() && !self.withdrawn(),
            Action::Withdraw => !self.withdrawn(),
            Action::StillHolds => self.established() && !self.withdrawn(),
            Action::Holds | Action::BothHold => false,
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]
    #[test]
    #[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
    fn postgres_review_interleavings_read_as_the_model_says(
        steps in prop::collection::vec((0..2usize, operation()), 1..18),
    ) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let store = store().await;
            let group = crate::history::token().unwrap();
            let machines = [
                machine(&store, &group, "node-0").await,
                machine(&store, &group, "node-1").await,
            ];
            let mut saved: Vec<Saved> = Vec::new();
            for (step, (node, operation)) in steps.into_iter().enumerate() {
                let name = format!("step-{step}");
                match operation {
                    Operation::Save { candidate: unsure } => {
                        let statement = format!("Statement {step}");
                        let body = if unsure { candidate(&statement) } else { body(&statement) };
                        let expected = super::save(&store, &machines[node], &name, body).await;
                        saved.push(Saved { node, id: expected.id, revision: 1, candidate: unsure, reviews: BTreeSet::new(), forgotten: false });
                    }
                    Operation::Revise(at) => {
                        let Some(record) = saved.get_mut(at).filter(|record| !record.forgotten) else { continue };
                        let statement = format!("Statement {step}");
                        let revise = Change::Revise {
 scope: None,
                            expected: Expected { id: record.id.clone(), revision: record.revision },
                            body: if record.candidate { candidate(&statement) } else { body(&statement) },
                            evidence: vec![citation("person")],
                        };
                        super::change(&store, &machines[record.node], &name, revise).await;
                        // The owner's later word: no earlier review applies.
                        record.revision += 1;
                        record.reviews.clear();
                    }
                    Operation::Review(at, action, stale) => {
                        let Some(record) = saved.get_mut(at) else { continue };
                        let expected = Expected { id: record.id.clone(), revision: record.revision + i64::from(stale) };
                        // The machine that does not own the record reviews it.
                        let request = review(&machines[record.node], &expected, action, &name);
                        let result = store.review_record(&machines[1 - record.node], &request).await;
                        let takes = !record.forgotten && !stale && record.takes(action);
                        prop_assert_eq!(result.is_ok(), takes, "{:?} of {:?} at step {}", action, record.reviews, step);
                        if takes {
                            record.reviews.insert(action.name());
                        }
                    }
                    Operation::Forget(at) => {
                        let Some(record) = saved.get_mut(at).filter(|record| !record.forgotten) else { continue };
                        let forget = Change::Forget { expected: Expected { id: record.id.clone(), revision: record.revision } };
                        super::change(&store, &machines[record.node], &name, forget).await;
                        record.forgotten = true;
                    }
                }
            }
            for record in &saved {
                let get = records::Get { id: record.id.clone(), ..Default::default() };
                let found = store.get_record(&machines[record.node], &get).await;
                if record.forgotten {
                    prop_assert!(found.is_err());
                    continue;
                }
                let found = found.unwrap();
                prop_assert_eq!(found.current_revision, record.revision);
                let shown = &found.revisions[0].body;
                prop_assert_eq!(shown.review == Review::Established, record.established());
                prop_assert_eq!(super::super::validity::ended(&shown.details), record.withdrawn());
                let reviews: BTreeSet<&str> = found.reviews.iter().map(|review| review.action.name()).collect();
                prop_assert_eq!(&reviews, &record.reviews);
            }
            // No review outlives its record, and none is of a later revision
            // than its record's.
            let orphans: i64 = sqlx::query_scalar("SELECT count(*) FROM mash.record_reviews d JOIN mash.records r ON r.group_id=d.group_id AND r.node_id=d.node_id AND r.id=d.record_id WHERE d.group_id=$1 AND (r.forgotten OR d.revision>r.revision)")
                .bind(&group).fetch_one(&store.pool).await.unwrap();
            prop_assert_eq!(orphans, 0);
            Ok(())
        })?;
    }
}

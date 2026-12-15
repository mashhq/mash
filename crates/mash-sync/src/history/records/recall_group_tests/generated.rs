//! Generated operations on two or three machines, checked against a model of
//! which records hold that knows nothing of how recall ranks or collapses.
use super::{Body, Change, Identity, Mutation, Review, body, citation, machine, preference};
use super::{project_chat, recall, records, repository, request, save, store};
use crate::history::tests::message;
use crate::role::Role;
use proptest::prelude::*;
use records::{DecisionState, Details, Expected, NoteState, PreferenceState, Receipt};
use std::collections::{BTreeMap, BTreeSet};

const STATEMENTS: [&str; 3] = [
    "Use stock PostgreSQL",
    "Prefer small commits",
    "Keep tests bounded",
];

#[derive(Debug, Clone)]
enum Operation {
    Note(usize),
    Preference(usize, bool),
    Supersede(usize, usize),
    Withdraw(usize),
    Forget(usize),
    /// The cited message changes, so every record on the machine is stale.
    EditSource,
}

fn operation() -> impl Strategy<Value = Operation> {
    prop_oneof![
        3 => (0..3usize).prop_map(Operation::Note),
        3 => (0..3usize, any::<bool>()).prop_map(|(at, candidate)| Operation::Preference(at, candidate)),
        2 => (0..8usize, 0..3usize).prop_map(|(record, at)| Operation::Supersede(record, at)),
        1 => (0..8usize).prop_map(Operation::Withdraw),
        1 => (0..8usize).prop_map(Operation::Forget),
        1 => Just(Operation::EditSource),
    ]
}

/// A saved record as the model sees it.
struct Saved {
    node: usize,
    expected: Expected,
    body: Body,
    holds: bool,
}

/// The records recall may return by default: live, current or candidate, on
/// machines whose evidence still stands.
#[derive(Default)]
struct Model {
    saved: Vec<Saved>,
    stale: BTreeSet<usize>,
}

impl Model {
    fn recallable(&self) -> BTreeMap<(String, String), BTreeSet<String>> {
        let mut found: BTreeMap<_, BTreeSet<String>> = BTreeMap::new();
        for saved in self
            .saved
            .iter()
            .filter(|saved| saved.holds && !self.stale.contains(&saved.node))
        {
            let key = (
                saved.body.details.kind().to_owned(),
                saved.body.statement.to_lowercase(),
            );
            found
                .entry(key)
                .or_default()
                .insert(format!("node-{}", saved.node));
        }
        found
    }

    fn add(&mut self, node: usize, receipt: Receipt, body: Body) {
        let expected = Expected {
            id: receipt.record_id,
            revision: receipt.revision,
        };
        let holds = true;
        self.saved.push(Saved {
            node,
            expected,
            body,
            holds,
        });
    }

    fn holds_copy(&self, node: usize, body: &Body) -> bool {
        self.saved.iter().any(|saved| {
            saved.node == node
                && saved.holds
                && saved.body.statement == body.statement
                && saved.body.review == body.review
                && saved.body.details.kind() == body.details.kind()
        })
    }

    fn pick(&self, node: usize, index: usize) -> Option<usize> {
        let mine = (0..self.saved.len())
            .filter(|at| self.saved[*at].node == node && self.saved[*at].holds);
        let mine = mine.collect::<Vec<_>>();
        (!mine.is_empty()).then(|| mine[index % mine.len()])
    }
}

fn retired(mut body: Body) -> Body {
    match &mut body.details {
        Details::Note { state } => *state = NoteState::Withdrawn,
        Details::Preference { state, .. } => *state = PreferenceState::Withdrawn,
        Details::Decision { state, .. } => *state = DecisionState::Withdrawn,
    }
    body
}

async fn apply(
    store: &crate::history::HistoryStore,
    machines: &[Identity],
    model: &mut Model,
    step: usize,
    node: usize,
    operation: Operation,
) {
    let identity = &machines[node];
    let operation_id = format!("step-{step}");
    let mutate = |change| Mutation {
        operation_id: operation_id.clone(),
        change,
    };
    match operation {
        Operation::Note(at) | Operation::Preference(at, _) => {
            let body = match operation {
                Operation::Preference(_, candidate) => preference(
                    STATEMENTS[at],
                    if candidate {
                        Review::Candidate
                    } else {
                        Review::Established
                    },
                ),
                _ => body(STATEMENTS[at]),
            };
            match save(store, identity, &operation_id, repository(), body.clone()).await {
                Ok(receipt) => model.add(node, receipt, body),
                // Saving is refused only for an exact live copy or stale evidence.
                Err(error) => assert!(
                    model.stale.contains(&node) || model.holds_copy(node, &body),
                    "{error:?}"
                ),
            }
        }
        Operation::Supersede(record, at) => {
            let Some(index) = model.pick(node, record) else {
                return;
            };
            let saved = &model.saved[index];
            let body = Body {
                statement: STATEMENTS[at].into(),
                review: Review::Established,
                ..saved.body.clone()
            };
            let change = Change::Supersede {
                scope: None,
                expected: saved.expected.clone(),
                body: body.clone(),
                evidence: vec![citation("person")],
            };
            if let Ok(receipt) = store.mutate_record(identity, &mutate(change)).await {
                model.saved[index].holds = false;
                model.add(node, receipt, body);
            }
        }
        Operation::Withdraw(record) => {
            let Some(index) = model.pick(node, record) else {
                return;
            };
            let saved = &model.saved[index];
            let change = Change::Revise {
                scope: None,
                expected: saved.expected.clone(),
                body: retired(saved.body.clone()),
                evidence: vec![citation("person")],
            };
            if store.mutate_record(identity, &mutate(change)).await.is_ok() {
                model.saved[index].holds = false;
            }
        }
        Operation::Forget(record) => {
            let Some(index) = model.pick(node, record) else {
                return;
            };
            let change = Change::Forget {
                expected: model.saved[index].expected.clone(),
            };
            if store.mutate_record(identity, &mutate(change)).await.is_ok() {
                model.saved[index].holds = false;
            }
        }
        Operation::EditSource => {
            let mut edited = message("person", 0, Role::User);
            edited.content = format!("edited at step {step}");
            edited.projection.clone_from(&edited.content);
            let mut transaction = store.write(identity).await.unwrap();
            crate::history::replace_chat(&mut transaction, identity, &project_chat(), &[edited])
                .await
                .unwrap();
            transaction.commit().await.unwrap();
            model.stale.insert(node);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]
    #[test]
    #[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
    fn postgres_group_recall_returns_each_holding_statement_once(
        count in 2..=3usize,
        steps in prop::collection::vec((0..3usize, operation()), 1..14),
    ) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let store = store().await;
            let group = crate::history::token().unwrap();
            let mut machines = Vec::new();
            for node in 0..count {
                machines.push(machine(&store, &group, &format!("node-{node}")).await);
            }
            let mut model = Model::default();
            for (step, (node, operation)) in steps.into_iter().enumerate() {
                apply(&store, &machines, &mut model, step, node % count, operation).await;
            }
            let mut ask = request(repository());
            ask.limit = Some(20);
            ask.byte_budget = Some(32768);
            let found = recall(&store, &machines[0], &ask).await;
            prop_assert!(!found.truncated);
            let mut returned = BTreeMap::new();
            for item in &found.records {
                prop_assert!(matches!(item.status, records::recall::Status::Current | records::recall::Status::Candidate));
                let saved = model.saved.iter().find(|saved| Some(format!("node-{}", saved.node)) == item.node_id && saved.expected.id == item.id);
                prop_assert!(saved.is_some_and(|saved| saved.holds), "{} on {:?} no longer holds", item.id, item.node_id);
                let key = (item.body.details.kind().to_owned(), item.body.statement.to_lowercase());
                let machines = item.node_id.iter().chain(&item.also_on).cloned().collect::<BTreeSet<_>>();
                prop_assert!(returned.insert(key, machines).is_none(), "a statement was recalled twice");
            }
            prop_assert_eq!(returned, model.recallable());
            Ok(())
        })?;
    }
}

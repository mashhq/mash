//! Generated record histories against an independently kept event list.
use super::{apply, cite, expected, note, read, text};
use crate::{
    history::analytics::Scalar,
    records::{self, AssertionRelation, Change, EvidenceUse, NoteState, Receipt, Scope},
};
use proptest::prelude::*;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy)]
enum Step {
    Revise,
    Withdraw,
    Restore,
    Supersede,
    Confirm(bool),
    Link,
    Forget,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        Just(Step::Revise),
        Just(Step::Withdraw),
        Just(Step::Restore),
        Just(Step::Supersede),
        any::<bool>().prop_map(Step::Confirm),
        Just(Step::Link),
        Just(Step::Forget),
    ]
}

/// The record being changed: its receipt, whether it is withdrawn and which
/// messages its current revision cites.
struct Head {
    receipt: Receipt,
    withdrawn: bool,
    cited: BTreeSet<&'static str>,
}

/// One expected `memory_events` row: record, event, revision and related
/// record. A supersession's related record is named only while it lives.
type Event = (String, &'static str, Option<i64>, Option<String>);

#[derive(Default)]
struct Model {
    events: Vec<Event>,
    linked: BTreeSet<String>,
    forgotten: BTreeSet<String>,
}

impl Model {
    fn push(&mut self, receipt: &Receipt, event: &'static str, related: Option<&str>) {
        self.events.push((
            receipt.record_id.clone(),
            event,
            Some(receipt.revision),
            related.map(str::to_owned),
        ));
    }

    fn rows(&self) -> Vec<String> {
        let mut rows = self
            .events
            .iter()
            .filter(|(id, ..)| !self.forgotten.contains(id))
            .map(|(id, event, revision, related)| {
                let related = related
                    .as_ref()
                    .filter(|related| !self.forgotten.contains(*related));
                let (chat, agent) = if *event == "linked" {
                    (Scalar::Null, Scalar::Null)
                } else {
                    (text("chat"), text("opencode"))
                };
                let row = vec![
                    text(id),
                    text(event),
                    revision.map_or(Scalar::Null, Scalar::Integer),
                    related.map_or(Scalar::Null, |related| text(related)),
                    chat,
                    agent,
                ];
                format!("{row:?}")
            })
            .collect::<Vec<_>>();
        rows.sort();
        rows
    }
}

fn body(statement: &str, withdrawn: bool) -> records::Body {
    note(
        statement,
        if withdrawn {
            NoteState::Withdrawn
        } else {
            NoteState::Active
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6))]
    #[test]
    #[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
    fn postgres_analytics_memory_events_match_generated_record_histories(steps in prop::collection::vec(step(), 1..10)) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let (store, identity) = super::store().await;
            let nodes = [identity.node_id.clone()];
            let mut model = Model::default();
            let mut operations = 0;
            let mut operation = || { operations += 1; format!("operation-{operations}") };
            let create = |statement: String| Change::Create {
                scope: Scope::Personal,
                body: body(&statement, false),
                evidence: vec![cite("message-0", EvidenceUse::Endorsement)],
                on_duplicate: records::DuplicatePolicy::Report,
            };
            let anchor = apply(&store, &identity, "anchor", create("anchor".into())).await;
            model.push(&anchor, "saved", None);
            let mut head: Option<Head> = None;
            for step in steps {
                let name = operation();
                let Some(current) = head.as_mut() else {
                    let receipt = apply(&store, &identity, &name, create(name.clone())).await;
                    model.push(&receipt, "saved", None);
                    head = Some(Head { receipt, withdrawn: false, cited: BTreeSet::from(["message-0"]) });
                    continue;
                };
                let revise = |withdrawn: bool| Change::Revise {
 scope: None,
                    expected: expected(&current.receipt),
                    body: body(&name, withdrawn),
                    evidence: vec![cite("message-0", EvidenceUse::Endorsement)],
                };
                match step {
                    Step::Revise | Step::Withdraw | Step::Restore => {
                        let (withdrawn, event) = match step {
                            Step::Revise => (current.withdrawn, "revised"),
                            Step::Withdraw if !current.withdrawn => (true, "withdrawn"),
                            Step::Restore if current.withdrawn => (false, "revised"),
                            _ => continue,
                        };
                        current.receipt = apply(&store, &identity, &name, revise(withdrawn)).await;
                        current.withdrawn = withdrawn;
                        current.cited = BTreeSet::from(["message-0"]);
                        model.push(&current.receipt, event, None);
                    }
                    Step::Supersede if !current.withdrawn => {
                        let successor = apply(&store, &identity, &name, Change::Supersede {
 scope: None,
                            expected: expected(&current.receipt),
                            body: body(&name, false),
                            evidence: vec![cite("message-0", EvidenceUse::Endorsement)],
                        }).await;
                        let retired = successor.related.clone().unwrap();
                        let retired = Receipt { record_id: retired.id, revision: retired.revision, related: None, related_node: None, reused: false, may_conflict: Vec::new() };
                        model.push(&retired, "superseded", Some(&successor.record_id));
                        model.push(&successor, "saved", Some(&retired.record_id));
                        head = Some(Head { receipt: successor, withdrawn: false, cited: BTreeSet::from(["message-0"]) });
                    }
                    Step::Confirm(second) if !current.withdrawn => {
                        let message = if second { "message-1" } else { "message-2" };
                        apply(&store, &identity, &name, Change::Confirm {
                            expected: expected(&current.receipt),
                            evidence: vec![cite(message, EvidenceUse::Endorsement)],
                        }).await;
                        if current.cited.insert(message) {
                            model.push(&current.receipt, "confirmed", None);
                        }
                    }
                    Step::Link if !current.withdrawn => {
                        apply(&store, &identity, &name, Change::Link {
                            expected: expected(&current.receipt),
                            target: expected(&anchor),
                            relation: AssertionRelation::Supports,
                        }).await;
                        if model.linked.insert(current.receipt.record_id.clone()) {
                            model.events.push((current.receipt.record_id.clone(), "linked", None, Some(anchor.record_id.clone())));
                        }
                    }
                    Step::Forget => {
                        apply(&store, &identity, &name, Change::Forget { expected: expected(&current.receipt) }).await;
                        model.forgotten.insert(current.receipt.record_id.clone());
                        head = None;
                    }
                    _ => {}
                }
            }
            let rows = read(&store, &identity, &nodes, "SELECT record_id,event,revision,related_id,chat_id,agent FROM memory_events").await;
            let mut found = rows.iter().map(|row| format!("{row:?}")).collect::<Vec<_>>();
            found.sort();
            prop_assert_eq!(found, model.rows());
            let timed = read(&store, &identity, &nodes, "SELECT count(*) FROM memory_events WHERE occurred_at IS NULL").await;
            prop_assert_eq!(timed, vec![vec![Scalar::Integer(0)]]);
            store.retire(&identity).await.unwrap();
            Ok(())
        })?;
    }
}

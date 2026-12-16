//! Generated reads and forgets against an independently kept count: what
//! `memory_reads` shows and what a record's `reads` says must both equal it.
use super::{Read, save};
use crate::{
    history::analytics::{
        Scalar,
        memory_tests::{apply, expected, read, store},
    },
    records::{self, Change},
};
use proptest::prelude::*;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy)]
enum How {
    Recall,
    Lookup,
    List,
    Injected,
    Dashboard,
    Failed,
}

#[derive(Debug, Clone, Copy)]
enum Step {
    /// A read naming the first record and, when it differs, the second.
    Read(How, usize, usize),
    Forget(usize),
}

fn step() -> impl Strategy<Value = Step> {
    let how = prop_oneof![
        Just(How::Recall),
        Just(How::Lookup),
        Just(How::List),
        Just(How::Injected),
        Just(How::Dashboard),
        Just(How::Failed),
    ];
    prop_oneof![
        6 => (how, 0..3_usize, 0..3_usize).prop_map(|(how, first, second)| Step::Read(how, first, second)),
        1 => (0..3_usize).prop_map(Step::Forget),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6))]
    #[test]
    #[ignore = "requires disposable PostgreSQL owner and restricted analytics reader URLs"]
    fn postgres_analytics_memory_reads_match_generated_reads_and_forgets(steps in prop::collection::vec(step(), 1..24)) {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async {
            let (store, identity) = store().await;
            let group = identity.group_id.as_str();
            let nodes = [identity.node_id.clone()];
            let mut saved = Vec::new();
            for (index, message) in ["message-0", "message-1", "message-2"].into_iter().enumerate() {
                saved.push(Some(save(&store, &identity, &format!("record {index}"), message).await));
            }
            let ids: Vec<String> = saved.iter().flatten().map(|receipt| receipt.record_id.clone()).collect();
            // The reads the log should still hold, each with the records
            // it named, and the records since forgotten.
            let mut kept: Vec<(How, Vec<usize>)> = Vec::new();
            for (at, step) in (1_000_i64..).zip(steps) {
                match step {
                    Step::Read(how, first, second) => {
                        let event = match how {
                            How::Recall => Read::asked("recall_records", at),
                            How::Lookup => Read::asked("get_record", at),
                            How::List => Read::asked("list_records", at).by(Some("cli"), Some("codex")),
                            How::Injected => Read::injected(at),
                            How::Dashboard => Read::asked("list_records", at).by(Some("dashboard"), None),
                            How::Failed => Read { outcome: "error", ..Read::asked("recall_records", at) },
                        };
                        let mut named = vec![first];
                        if second != first {
                            named.push(second);
                        }
                        // A read naming a forgotten record is one that raced
                        // its forget: it stays in the log, counted only for
                        // the live records it also named.
                        named.iter().fold(event, |event, index| event.naming("analytics", &ids[*index])).seed(&store, group).await;
                        kept.push((how, named));
                    }
                    Step::Forget(index) => {
                        let Some(receipt) = saved[index].take() else { continue };
                        apply(&store, &identity, &format!("forget-{at}"), Change::Forget { expected: expected(&receipt) }).await;
                        // Forgetting a record deletes every read that named it.
                        kept.retain(|(_, named)| !named.contains(&index));
                    }
                }
            }
            // Asked and injected reads of each live record.
            let mut model: BTreeMap<String, (i64, i64)> = saved.iter().flatten().map(|receipt| (receipt.record_id.clone(), (0, 0))).collect();
            for (how, named) in kept {
                for index in named {
                    let Some((asked, injected)) = model.get_mut(&ids[index]) else { continue };
                    match how {
                        How::Recall | How::Lookup | How::List => *asked += 1,
                        How::Injected => *injected += 1,
                        How::Dashboard | How::Failed => {}
                    }
                }
            }
            let viewed = read(&store, &identity, &nodes,
                "SELECT m.id,
                        count(r.record_id) FILTER (WHERE r.asked AND r.tool <> 'dashboard') AS asked,
                        count(r.record_id) FILTER (WHERE NOT r.asked) AS shown
                 FROM memory_records m
                 LEFT JOIN memory_reads r ON (r.source_id,r.record_id)=(m.source_id,m.id)
                 GROUP BY m.id ORDER BY m.id").await;
            let expected_rows: Vec<Vec<Scalar>> = model.iter().map(|(id, (asked, injected))| {
                vec![Scalar::Text(id.clone()), Scalar::Integer(*asked), Scalar::Integer(*injected)]
            }).collect();
            prop_assert_eq!(viewed, expected_rows);
            let page = store.list_records(&identity, &records::List {
                include_inactive: true,
                reads: true,
                ..Default::default()
            }).await.unwrap();
            let served: BTreeMap<String, (i64, i64)> = page.records.iter().map(|record| {
                let reads = record.reads.clone().unwrap();
                (record.id.clone(), (i64::try_from(reads.asked).unwrap(), i64::try_from(reads.injected).unwrap()))
            }).collect();
            prop_assert_eq!(served, model);
            store.retire(&identity).await.unwrap();
            Ok(())
        })?;
    }
}

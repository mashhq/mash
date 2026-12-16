//! A source sent as a delta leaves exactly what sending it whole leaves, and
//! a delta whose base the service no longer holds is rejected untouched and
//! then sent whole.
use super::tests::{begin, start, upload};
use super::{HistoryStore, Identity};
use crate::delivery::base::{SourceBase, WINDOW};
use crate::history::writing::tests::snapshot;
use crate::{message_context::MessageContext, role::Role};
use mash_silver::{
    NormalizedMessage,
    ingestion::{Base, Command, Outcome, chain::Chain},
};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Change {
    Append(Vec<u8>),
    /// A reply still being written: one of the last messages changes.
    EditFromEnd(usize, u8),
    /// A compaction or rewind rewrote the start.
    EditFromStart(usize, u8),
    Truncate(usize),
    /// The service lost what the client last sent.
    Forget,
    /// A scan removed the source, as one that no longer finds it does; the
    /// client's base outlives it.
    Removed,
    /// The client sends a delta but loses its acknowledgement and resends.
    LostAcknowledgement,
    /// The service restarts between commits, with new connections.
    Restart,
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        6 => proptest::collection::vec(any::<u8>(), 0..6).prop_map(Change::Append),
        2 => (0usize..20, any::<u8>()).prop_map(|(at, text)| Change::EditFromEnd(at, text)),
        1 => (0usize..40, any::<u8>()).prop_map(|(at, text)| Change::EditFromStart(at, text)),
        1 => (0usize..40).prop_map(Change::Truncate),
        1 => Just(Change::Forget),
        1 => Just(Change::Removed),
        1 => Just(Change::LostAcknowledgement),
        1 => Just(Change::Restart),
    ]
}

/// The source: each message's identity and text. A Claude Code source also
/// has lineage: each message's parent is the one before, and every third
/// message has a parent-only node of its own.
#[derive(Default)]
struct Source {
    messages: Vec<(u16, u8)>,
    next: u16,
    claude: bool,
}

impl Source {
    fn apply(&mut self, change: &Change) {
        let len = self.messages.len();
        match change {
            Change::Append(texts) => {
                for text in texts {
                    self.messages.push((self.next, *text));
                    self.next += 1;
                }
            }
            Change::EditFromEnd(at, text) if *at < len => {
                self.messages[len - 1 - at].1 =
                    self.messages[len - 1 - at].1.wrapping_add(text | 1);
            }
            Change::EditFromStart(at, text) if *at < len => {
                self.messages[*at].1 = self.messages[*at].1.wrapping_add(text | 1);
            }
            Change::Truncate(to) => self.messages.truncate(*to),
            _ => {}
        }
    }

    fn rows(&self) -> Vec<NormalizedMessage> {
        self.messages
            .iter()
            .enumerate()
            .map(|(ordinal, (id, text))| NormalizedMessage {
                source: None,
                id: format!("m{id}"),
                ordinal: i64::try_from(ordinal).unwrap(),
                role: if ordinal % 2 == 0 {
                    Role::User
                } else {
                    Role::Assistant
                },
                context: match (self.claude, ordinal) {
                    (false, _) => MessageContext::Linear,
                    (true, 0) => MessageContext::Root,
                    (true, _) => MessageContext::Parent {
                        id: format!("m{}", self.messages[ordinal - 1].0),
                    },
                },
                content: format!("text {text} of m{id}"),
                dialogue_text: None,
                created_at: Some(1000 + i64::try_from(ordinal).unwrap()),
                attachments: Vec::new(),
                tools: crate::tools::Activity::default(),
                origin: mash_model::message_origin::MessageOrigin::Person,
            })
            .collect()
    }

    fn lineage(&self) -> mash_silver::claude::Lineage {
        let mut lineage = mash_silver::claude::Lineage::new();
        if !self.claude {
            return lineage;
        }
        let mut parent: Option<String> = None;
        for (id, _) in &self.messages {
            let id = format!("m{id}");
            lineage.insert(id.clone(), parent.clone());
            if id.len() % 3 == 0 {
                lineage.insert(format!("p{id}"), Some(id.clone()));
            }
            parent = Some(id);
        }
        lineage
    }
}

struct Machine {
    identity: Identity,
    sequence: u64,
    attempts: u64,
    claude: bool,
}

impl Machine {
    async fn send(&mut self, store: &HistoryStore, command: Command) -> Outcome {
        self.sequence += 1;
        store
            .ingest(&self.identity, &upload(self.sequence, command))
            .await
            .unwrap()
            .outcome
    }

    fn start(&self, scan: &str) -> Command {
        let mut command = start(scan);
        if let Command::StartScan { provider, .. } = &mut command
            && self.claude
        {
            *provider = crate::provider::Provider::ClaudeCode;
        }
        command
    }

    fn begin(&self, scan: &str, attempt: &str) -> Command {
        let mut command = begin(scan, attempt);
        if let Command::BeginSource { source, .. } = &mut command
            && self.claude
        {
            source.provider = crate::provider::Provider::ClaudeCode;
        }
        command
    }

    /// One scan that sends `rows` from `from` on, continuing `base`, and
    /// `lineage`, whole or what changed since the base.
    async fn commit(
        &mut self,
        store: &HistoryStore,
        rows: &[NormalizedMessage],
        lineage: &mash_silver::claude::Lineage,
        base: Option<Base>,
        lose_acknowledgement: bool,
    ) -> Outcome {
        self.attempts += 1;
        let scan = format!("scan-{}", self.attempts);
        let attempt = format!("attempt-{}", self.attempts);
        let from = base
            .as_ref()
            .map_or(0, |base| usize::try_from(base.messages).unwrap());
        self.send(store, self.start(&scan)).await;
        let mut header = self.begin(&scan, &attempt);
        if let Command::BeginSource { base: sent, .. } = &mut header {
            *sent = base;
        }
        self.send(store, header).await;
        let entries: Vec<_> = lineage.iter().collect();
        for chunk in entries.chunks(3) {
            let parents = chunk
                .iter()
                .map(|(key, parent)| ((*key).clone(), (*parent).clone()))
                .collect();
            let command = Command::AppendLineage {
                attempt: attempt.clone(),
                parents,
            };
            self.send(store, command).await;
        }
        let tail = &rows[from..];
        for (index, chunk) in tail.chunks(4).enumerate() {
            let command = Command::AppendMessages {
                attempt: attempt.clone(),
                offset: index as u64 * 4,
                messages: chunk.to_vec(),
            };
            self.send(store, command).await;
        }
        let commit = Command::CommitSource {
            attempt,
            messages: tail.len() as u64,
        };
        let outcome = self.send(store, commit.clone()).await;
        if lose_acknowledgement {
            // The same upload again: the service answers from its receipt.
            self.sequence -= 1;
            assert_eq!(self.send(store, commit).await, outcome);
        }
        self.send(
            store,
            Command::FinishScan {
                scan,
                complete: false,
            },
        )
        .await;
        outcome
    }
}

impl Machine {
    async fn remove(&mut self, store: &HistoryStore) {
        self.attempts += 1;
        let scan = format!("scan-{}", self.attempts);
        let Command::BeginSource { source, stamp, .. } = self.begin(&scan, "unused") else {
            unreachable!()
        };
        self.send(store, self.start(&scan)).await;
        let removed = Command::RemoveSource {
            scan: scan.clone(),
            source,
            stamp,
        };
        assert_eq!(self.send(store, removed).await, Outcome::Applied);
        self.send(
            store,
            Command::FinishScan {
                scan,
                complete: false,
            },
        )
        .await;
    }
}

fn chain(rows: &[NormalizedMessage]) -> Vec<Chain> {
    let mut last = Chain::start();
    rows.iter()
        .map(|row| {
            last = last.push(row).unwrap();
            last
        })
        .collect()
}

fn acknowledged(chain: &[Chain], lineage: &mash_silver::claude::Lineage) -> Option<SourceBase> {
    (!chain.is_empty()).then(|| SourceBase {
        lineage: (!lineage.is_empty()).then(|| lineage.clone()),
        interpretation_version: mash_silver::certificate::interpretation_version(
            crate::provider::Provider::ClaudeCode,
        ),
        recipe: String::new(),
        messages: chain.len() as u64,
        chain: chain[chain.len().saturating_sub(WINDOW)..]
            .iter()
            .map(|value| value.hex())
            .collect(),
    })
}

/// The base a delta continues, and its lineage: what changed since the
/// base when the lineage only grew, else all of it.
fn continuing(
    base: Option<&SourceBase>,
    messages: u64,
    value: Chain,
    lineage: &mash_silver::claude::Lineage,
) -> (Base, mash_silver::claude::Lineage) {
    let grown = base
        .and_then(|base| base.lineage.as_ref())
        .and_then(|acknowledged| crate::delivery::base::lineage_delta(acknowledged, lineage));
    let (sent, digest) = grown.map_or_else(
        || (lineage.clone(), None),
        |(grown, digest)| (grown, Some(digest)),
    );
    let base = Base {
        messages,
        chain: value.hex(),
        lineage: digest,
    };
    (base, sent)
}

/// Counts over all cases, so the property is known to have sent deltas,
/// rejected stale ones and kept prefixes.
#[derive(Default)]
struct Seen {
    deltas: u64,
    rejected: u64,
    lineage_deltas: u64,
}

async fn case(first: &HistoryStore, claude: bool, changes: &[Change], seen: &mut Seen) {
    let mut restarted: Option<HistoryStore> = None;
    let store = first;
    let group = crate::history::token().unwrap();
    let machine = |node: &str| Machine {
        identity: Identity {
            group_id: group.clone(),
            node_id: node.into(),
            generation: String::new(),
            dimensions: 384,
        },
        sequence: 0,
        attempts: 0,
        claude,
    };
    let (mut delta, mut whole) = (machine("delta"), machine("whole"));
    store.admit(&delta.identity).await.unwrap();
    store.admit(&whole.identity).await.unwrap();
    let mut source = Source {
        claude,
        ..Source::default()
    };
    let mut base: Option<SourceBase> = None;
    for change in changes {
        if matches!(change, Change::Restart) {
            restarted = Some(
                HistoryStore::open(&std::env::var("MASH_TEST_POSTGRES_URL").unwrap())
                    .await
                    .unwrap(),
            );
        }
        let store = restarted.as_ref().unwrap_or(store);
        source.apply(change);
        match change {
            Change::Forget => {
                for machine in [&delta, &whole] {
                    store.forget(&machine.identity, "chat").await.unwrap();
                }
            }
            Change::Removed => {
                for machine in [&mut delta, &mut whole] {
                    machine.remove(store).await;
                }
            }
            _ => {}
        }
        let rows = source.rows();
        let lineage = source.lineage();
        let chain = chain(&rows);
        let continued = base.as_ref().and_then(|base| base.continues(&chain));
        let lose = matches!(change, Change::LostAcknowledgement);
        let outcome = match continued {
            Some((messages, value)) => {
                seen.deltas += 1;
                let (sent, sent_lineage) = continuing(base.as_ref(), messages, value, &lineage);
                seen.lineage_deltas += u64::from(sent.lineage.is_some());
                delta
                    .commit(store, &rows, &sent_lineage, Some(sent), lose)
                    .await
            }
            None => delta.commit(store, &rows, &lineage, None, lose).await,
        };
        if outcome != Outcome::Applied {
            // The client's answer to any delta not applied: the whole source.
            assert!(continued.is_some(), "{outcome:?}");
            seen.rejected += 1;
            assert_eq!(
                delta.commit(store, &rows, &lineage, None, false).await,
                Outcome::Applied
            );
        }
        base = acknowledged(&chain, &lineage);
        assert_eq!(
            whole.commit(store, &rows, &lineage, None, false).await,
            Outcome::Applied
        );
        assert_eq!(
            snapshot(store, &delta.identity).await,
            snapshot(store, &whole.identity).await,
            "{change:?}"
        );
        // The analytical projection follows canonical rows, column for column.
        for machine in [&delta, &whole] {
            crate::history::tests::message_analytics::assert_projection(store, &machine.identity)
                .await;
            crate::history::writing::tests::assert_derived(store, &machine.identity).await;
        }
    }
    store.retire(&delta.identity).await.unwrap();
    store.retire(&whole.identity).await.unwrap();
}

#[test]
#[ignore = "requires disposable PostgreSQL via MASH_TEST_POSTGRES_URL"]
fn postgres_a_source_sent_as_deltas_equals_it_sent_whole() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let store = runtime
        .block_on(HistoryStore::open(
            &std::env::var("MASH_TEST_POSTGRES_URL").unwrap(),
        ))
        .unwrap();
    let seen = std::cell::RefCell::new(Seen::default());
    // One known history first: grow, lose the source to a scan, grow again.
    let known = [
        Change::Append(vec![1, 2, 3, 4]),
        Change::Append(vec![5]),
        Change::Removed,
        Change::Append(vec![6]),
    ];
    for claude in [false, true] {
        runtime.block_on(case(&store, claude, &known, &mut seen.borrow_mut()));
    }
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases: 24,
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    runner
        .run(
            &(any::<bool>(), proptest::collection::vec(change(), 1..10)),
            |(claude, changes)| {
                runtime.block_on(case(&store, claude, &changes, &mut seen.borrow_mut()));
                Ok(())
            },
        )
        .unwrap();
    let seen = seen.into_inner();
    assert!(
        seen.deltas > 1 && seen.rejected > 0 && seen.lineage_deltas > 0,
        "{} {} {}",
        seen.deltas,
        seen.rejected,
        seen.lineage_deltas
    );
}

use super::*;
use crate::delivery::capture::{Reading, enqueue};
use mash_ingest::ingestion::{Command, Outcome, Receipt, Stamp};
use proptest::prelude::*;
use std::fmt::Write as _;

fn digest(label: u8) -> String {
    blake3::hash(&[label]).to_hex().to_string()
}

fn chain(labels: &[u8]) -> Vec<Chain> {
    let mut last = Chain::start();
    labels
        .iter()
        .map(|label| {
            last = last.next(&digest(*label)).unwrap();
            last
        })
        .collect()
}

/// The base a client keeps after the service acknowledged `labels`.
fn acknowledged(labels: &[u8]) -> SourceBase {
    let values = chain(labels);
    SourceBase {
        lineage: None,
        interpretation_version: mash_ingest::certificate::interpretation_version(
            crate::provider::Provider::ClaudeCode,
        ),
        recipe: String::new(),
        messages: labels.len() as u64,
        chain: values[values.len().saturating_sub(WINDOW)..]
            .iter()
            .map(|value| value.hex())
            .collect(),
    }
}

/// How a source changes between two reads.
#[derive(Clone, Debug)]
enum Change {
    Append(Vec<u8>),
    /// Rewrite one message counted from the end.
    EditFromEnd(usize, u8),
    /// Rewrite one message counted from the start: a compaction or rewind.
    EditFromStart(usize, u8),
    Truncate(usize),
}

fn change() -> impl Strategy<Value = Change> {
    prop_oneof![
        4 => proptest::collection::vec(any::<u8>(), 0..8).prop_map(Change::Append),
        2 => (0usize..24, any::<u8>()).prop_map(|(at, label)| Change::EditFromEnd(at, label)),
        1 => (0usize..40, any::<u8>()).prop_map(|(at, label)| Change::EditFromStart(at, label)),
        1 => (0usize..40).prop_map(Change::Truncate),
    ]
}

fn apply(labels: &mut Vec<u8>, change: &Change) {
    match change {
        Change::Append(more) => labels.extend(more),
        Change::EditFromEnd(at, label) => {
            if let Some(index) = labels.len().checked_sub(at + 1) {
                labels[index] = label.wrapping_add(1).max(1).wrapping_add(labels[index]);
            }
        }
        Change::EditFromStart(at, label) => {
            if let Some(slot) = labels.get_mut(*at) {
                *slot = label.wrapping_add(1).max(1).wrapping_add(*slot);
            }
        }
        Change::Truncate(to) => labels.truncate(*to),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// A delta continues the longest acknowledged prefix within the window
    /// that the new read still has, and nothing else: checked against the
    /// messages themselves rather than their chain values.
    #[test]
    fn a_delta_continues_exactly_the_longest_prefix_still_held(
        start in proptest::collection::vec(any::<u8>(), 1..40),
        changes in proptest::collection::vec(change(), 1..4),
    ) {
        let base = acknowledged(&start);
        let mut labels = start.clone();
        for change in &changes {
            apply(&mut labels, change);
        }
        let expected = (start.len().saturating_sub(WINDOW - 1).max(1)..=start.len())
            .rev()
            .find(|length| *length <= labels.len() && start[..*length] == labels[..*length]);
        let found = base.continues(&chain(&labels));
        prop_assert_eq!(found.map(|(messages, _)| usize::try_from(messages).unwrap()), expected);
        if let Some((messages, value)) = found {
            prop_assert_eq!(value, chain(&start)[usize::try_from(messages).unwrap() - 1]);
        }
    }

    /// The base kept after sending a delta equals the one kept after sending
    /// the same source whole.
    #[test]
    fn the_next_base_does_not_depend_on_how_the_source_was_sent(
        labels in proptest::collection::vec(any::<u8>(), 1..60),
        from in 0usize..60,
    ) {
        let from = from.min(labels.len());
        let values = chain(&labels);
        let mut whole = Tail::new(0, &[]);
        let mut delta = Tail::new(from as u64, &values[..from]);
        for (index, label) in labels.iter().enumerate() {
            let next = whole.last.next(&digest(*label)).unwrap();
            whole.last = next;
            whole.messages += 1;
            whole.chain.push_back(next);
            if whole.chain.len() > WINDOW {
                whole.chain.pop_front();
            }
            if index >= from {
                delta.last = delta.last.next(&digest(*label)).unwrap();
                delta.messages += 1;
                delta.chain.push_back(delta.last);
                if delta.chain.len() > WINDOW {
                    delta.chain.pop_front();
                }
            }
        }
        prop_assert_eq!(whole.base(crate::provider::Provider::ClaudeCode, "", None), delta.base(crate::provider::Provider::ClaudeCode, "", None));
        prop_assert_eq!(whole.base(crate::provider::Provider::ClaudeCode, "", None), Some(acknowledged(&labels)));
    }
}

fn claude(path: &std::path::Path, messages: usize) -> mash_ingest::Chat {
    let mut records = String::new();
    for ordinal in 0..messages {
        let parent = if ordinal == 0 {
            "null".to_owned()
        } else {
            format!("\"message-{}\"", ordinal - 1)
        };
        writeln!(records,
            "{{\"type\":\"user\",\"sessionId\":\"session\",\"uuid\":\"message-{ordinal}\",\"parentUuid\":{parent},\"message\":{{\"role\":\"user\",\"content\":\"hello {ordinal}\"}}}}"
        ).unwrap();
    }
    std::fs::write(path, records).unwrap();
    mash_ingest::parsers::parse_claude(path)
        .unwrap()
        .chat
        .unwrap()
}

fn stamp(size: u64) -> Stamp {
    Stamp {
        size_bytes: size,
        modified_ns: 10,
        fingerprint: String::new(),
        interpretation_version: mash_ingest::certificate::interpretation_version(
            crate::provider::Provider::ClaudeCode,
        ),
    }
}

/// Send the queue, answering each source commit with `commit`.
fn deliver(queue: &mut Queue, commit: &Outcome) -> Vec<Command> {
    let mut commands = Vec::new();
    while let Some(upload) = queue.front().unwrap() {
        let outcome = if matches!(upload.command, Command::CommitSource { .. }) {
            commit.clone()
        } else {
            Outcome::Applied
        };
        queue
            .acknowledge(&Receipt {
                instance: upload.instance,
                sequence: upload.sequence,
                digest: upload.digest,
                history_revision: 1,
                outcome,
            })
            .unwrap();
        commands.push(upload.command);
    }
    commands
}

fn read(queue: &mut Queue, chat: mash_ingest::Chat, size: u64) {
    let source = Source::from_native(chat.provider, &chat.source);
    let base = queue
        .base(&source)
        .filter(|base| base.compatible(crate::provider::Provider::ClaudeCode, ""));
    enqueue(
        queue,
        "scan".into(),
        format!("attempt-{size}"),
        chat,
        stamp(size),
        Reading {
            attachments: crate::attachments::Configuration::default(),
            policy: crate::redaction::Policy::ON,
            recipe: String::new(),
            base,
        },
    )
    .unwrap();
}

fn sent(commands: &[Command]) -> (Option<mash_ingest::ingestion::Base>, usize) {
    let base = commands.iter().find_map(|command| match command {
        Command::BeginSource { base, .. } => Some(base.clone()),
        _ => None,
    });
    let messages = commands
        .iter()
        .map(|command| match command {
            Command::AppendMessages { messages, .. } => messages.len(),
            _ => 0,
        })
        .sum();
    (base.flatten(), messages)
}

#[test]
fn a_grown_source_sends_only_what_follows_its_applied_base_and_a_rejected_delta_is_sent_whole() {
    let directory = tempfile::tempdir().unwrap();
    let file = tempfile::NamedTempFile::new().unwrap();
    let mut queue = Queue::open(directory.path(), "target").unwrap();
    let first = claude(file.path(), 200);
    let source = Source::from_native(first.provider, &first.source);
    read(&mut queue, first, 1);
    let (base, messages) = sent(&deliver(&mut queue, &Outcome::Applied));
    assert_eq!((base, messages), (None, 200));
    let kept = queue.base(&source).unwrap();
    assert_eq!((kept.messages, kept.chain.len()), (200, WINDOW));

    // Grown: only the three new messages go, continuing all 200.
    read(&mut queue, claude(file.path(), 203), 2);
    let (base, messages) = sent(&deliver(&mut queue, &Outcome::Applied));
    assert_eq!(base.unwrap().messages, 200);
    assert_eq!(messages, 3);
    assert_eq!(queue.base(&source).unwrap().messages, 203);
    assert!(queue.take_rejected_delta().is_none());

    // The service no longer holds it: the base goes and the pass is told to
    // send the whole source, which then leaves a new base.
    read(&mut queue, claude(file.path(), 205), 3);
    let (base, messages) = sent(&deliver(
        &mut queue,
        &Outcome::Rejected {
            message: "stale".into(),
        },
    ));
    assert_eq!((base.unwrap().messages, messages), (203, 2));
    assert!(queue.base(&source).is_none());
    assert_eq!(queue.take_rejected_delta(), Some(source.clone()));
    read(&mut queue, claude(file.path(), 205), 4);
    let (base, messages) = sent(&deliver(&mut queue, &Outcome::Applied));
    assert_eq!((base, messages), (None, 205));
    assert_eq!(queue.base(&source).unwrap().messages, 205);

    // A whole source that is rejected is not a delta: nothing to resend.
    queue.forget_base(&source);
    read(&mut queue, claude(file.path(), 206), 5);
    deliver(
        &mut queue,
        &Outcome::Rejected {
            message: "invalid".into(),
        },
    );
    assert!(queue.take_rejected_delta().is_none());
}

#[test]
fn a_base_file_without_its_queue_is_removed() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("base-old.json"), b"{}").unwrap();
    drop(Queue::open(directory.path(), "target").unwrap());
    assert!(!directory.path().join("base-old.json").exists());
}

#[test]
fn a_lineage_that_only_grew_is_sent_as_what_changed_and_one_that_lost_an_entry_whole() {
    let entry = |key: &str, parent: Option<&str>| (key.to_owned(), parent.map(str::to_owned));
    let acknowledged =
        mash_ingest::claude::Lineage::from([entry("a", None), entry("b", Some("a"))]);
    let grown = mash_ingest::claude::Lineage::from([
        entry("a", None),
        entry("b", Some("a")),
        entry("c", Some("b")),
    ]);
    let (changed, digest) = lineage_delta(&acknowledged, &grown).unwrap();
    assert_eq!(
        changed,
        mash_ingest::claude::Lineage::from([entry("c", Some("b"))])
    );
    assert_eq!(digest, mash_ingest::ingestion::chain::lineage(&grown));
    let moved = mash_ingest::claude::Lineage::from([entry("a", None), entry("b", None)]);
    assert_eq!(
        lineage_delta(&acknowledged, &moved).unwrap().0,
        mash_ingest::claude::Lineage::from([entry("b", None)])
    );
    let shrunk = mash_ingest::claude::Lineage::from([entry("a", None)]);
    assert!(lineage_delta(&acknowledged, &shrunk).is_none());
}

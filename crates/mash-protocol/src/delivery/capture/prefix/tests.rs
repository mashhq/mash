use super::*;
use crate::{attachments, message_context::MessageContext, redaction, role::Role};
use mash_ingest::NormalizedMessage;

fn messages(count: i64) -> Vec<NormalizedMessage> {
    (0..count)
        .map(|ordinal| NormalizedMessage {
            source: None,
            id: format!("message-{ordinal}"),
            ordinal,
            context: MessageContext::Linear,
            role: Role::Assistant,
            content: format!(
                "record {ordinal} <private>hidden</private> {}",
                "Reconcile the import report with the edited record and verify the resulting invoice. ".repeat(8),
            ),
            tools: Default::default(),
            dialogue_text: None,
            created_at: None,
            attachments: Vec::new(),
            origin: Default::default(),
        })
        .collect()
}

fn reading() -> Reading {
    Reading {
        attachments: attachments::Configuration::default(),
        policy: redaction::Policy::ON,
        recipe: String::new(),
        base: None,
    }
}

#[test]
fn source_prefix_workers_produce_identical_order_for_inline_and_staged_messages() {
    let raw = messages(2051);
    let inline = Messages::stage(raw.clone()).unwrap();
    let staged = Messages::stage_fixture(raw).unwrap();
    let prepared = Prepared::default();
    let reading = reading();
    let prefix = Prefix {
        messages: &inline,
        prepared: &prepared,
        attempt: "attempt",
        reading: &reading,
    };
    let expected = prefix.read(1).unwrap();
    assert_eq!(prefix.read(4).unwrap(), expected);
    let prefix = Prefix {
        messages: &staged,
        ..prefix
    };
    assert_eq!(prefix.read(4).unwrap(), expected);

    let dir = tempfile::tempdir().unwrap();
    let queue = Queue::open(dir.path(), "test-target").unwrap();
    let source = Source {
        provider: crate::provider::Provider::Codex,
        key: "a".repeat(64),
    };
    queue.keep_prepared(&source, "", expected.clone()).unwrap();
    let prepared = queue.prepared(&source, "");
    let mut edited = messages(2051);
    edited[1024].content.push_str(" changed");
    let staged = Messages::stage_fixture(edited).unwrap();
    let actual = Prefix {
        messages: &staged,
        prepared: &prepared,
        ..prefix
    }
    .read(4)
    .unwrap();
    assert_eq!(actual[..1024], expected[..1024]);
    assert_ne!(actual[1024], expected[1024]);
    assert_eq!(actual[1025..], expected[1025..]);
}

#[test]
#[ignore = "manual source prefix throughput comparison"]
fn benchmark_source_prefix_worker_count() {
    let messages = Messages::stage(messages(8192)).unwrap();
    let prepared = Prepared::default();
    let reading = reading();
    let prefix = Prefix {
        messages: &messages,
        prepared: &prepared,
        attempt: "attempt",
        reading: &reading,
    };
    let expected = prefix.read(1).unwrap();
    for workers in [1, 2, 4, 8, 8, 4, 2, 1] {
        let started = std::time::Instant::now();
        let actual = prefix.read(workers).unwrap();
        eprintln!("{workers} workers: {:?}", started.elapsed());
        assert_eq!(actual, expected);
    }
}

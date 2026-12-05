use super::*;
use crate::provider::Provider;
use std::fs::{File, FileTimes};
use std::time::Duration;

struct Fixture {
    root: tempfile::TempDir,
    queue: Queue,
    history: HistorySource,
    policy: Policy,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("session.jsonl");
        write_codex(&path);
        let discovered =
            discovery::discover_history_files(Provider::Codex, &[root.path().to_owned()], true)
                .unwrap();
        let history = discovered.sources.into_iter().next().unwrap();
        let queue = Queue::open(&root.path().join("queue"), "target").unwrap();
        Self {
            root,
            queue,
            history,
            policy: Policy {
                attachments: crate::attachments::Configuration::default(),
                redaction: crate::redaction::Policy::ON,
                reread: false,
            },
        }
    }

    fn capture(&mut self, since_days: Option<u32>) -> Outcome {
        let cutoff = discovery::cutoff_modified_ns(SystemTime::now(), since_days).unwrap();
        capture_one(
            &mut self.queue,
            Provider::Codex,
            &self.history,
            "scan",
            cutoff,
            &recipe(&self.policy).unwrap(),
            &self.policy,
        )
        .unwrap()
    }

    fn acknowledge(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        while let Some(upload) = self.queue.front().unwrap() {
            self.queue
                .acknowledge(&mash_silver::ingestion::Receipt {
                    instance: upload.instance,
                    sequence: upload.sequence,
                    digest: upload.digest,
                    history_revision: 10,
                })
                .unwrap();
            commands.push(upload.command);
        }
        commands
    }

    fn age(&self) {
        File::options()
            .write(true)
            .open(&self.history.identity.path)
            .unwrap()
            .set_times(FileTimes::new().set_modified(SystemTime::now() - Duration::from_hours(72)))
            .unwrap();
    }
}

fn write_codex(path: &Path) {
    std::fs::write(path, concat!(
        "{\"type\":\"session_meta\",\"payload\":{\"id\":\"thread\"}}\n",
        "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"id\":\"request\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"postgres pooling\"}]}}\n"
    )).unwrap();
}

#[test]
fn delivery_native_rejection_remains_uncheckpointed_until_repaired() {
    let mut fixture = Fixture::new();
    std::fs::write(&fixture.history.identity.path, "{\n").unwrap();
    for _ in 0..2 {
        let rejected = fixture.capture(None);
        assert!(rejected.state == SourceState::Rejected);
        assert_eq!(rejected.malformed, 1);
        assert!(matches!(
            fixture.acknowledge().as_slice(),
            [Command::RejectSource { .. }]
        ));
        assert!(fixture.queue.state.checkpoints.is_empty());
    }
    write_codex(&fixture.history.identity.path);
    assert!(fixture.capture(None).state == SourceState::Uploaded);
    assert!(matches!(
        fixture.acknowledge().last(),
        Some(Command::CommitSource { messages: 1, .. })
    ));
    assert!(fixture.capture(None).state == SourceState::Unchanged);
}

#[test]
fn delivery_explicit_reread_respects_history_range_and_retains_checkpoint() {
    let mut fixture = Fixture::new();
    fixture.age();
    assert!(fixture.capture(None).state == SourceState::Uploaded);
    fixture.acknowledge();
    let checkpoints = fixture.queue.state.checkpoints.clone();
    fixture.policy.reread = true;
    assert!(fixture.capture(Some(1)).state == SourceState::Skipped);
    assert!(fixture.queue.front().unwrap().is_none());
    assert_eq!(fixture.queue.state.checkpoints, checkpoints);
    assert!(fixture.capture(None).state == SourceState::Uploaded);
    assert!(matches!(
        fixture.acknowledge().last(),
        Some(Command::CommitSource { .. })
    ));
}

#[test]
fn delivery_old_interpretation_checkpoint_is_reread_outside_history_range() {
    let mut fixture = Fixture::new();
    fixture.age();
    assert!(fixture.capture(None).state == SourceState::Uploaded);
    fixture.acknowledge();
    for checkpoint in fixture.queue.state.checkpoints.values_mut() {
        checkpoint.interpretation_version = 0;
    }
    crate::delivery::write(
        &fixture.root.path().join("queue/state.json"),
        &fixture.queue.state,
    )
    .unwrap();
    drop(fixture.queue);
    fixture.queue = Queue::open(&fixture.root.path().join("queue"), "target").unwrap();
    assert!(fixture.capture(Some(1)).state == SourceState::Uploaded);
    fixture.acknowledge();
    assert!(fixture.capture(Some(1)).state == SourceState::Skipped);
    assert!(fixture.queue.front().unwrap().is_none());
}

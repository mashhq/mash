use super::*;
use crate::provider::Provider;
use std::fs::{File, FileTimes};
use std::time::Duration;

struct Fixture {
    root: tempfile::TempDir,
    queue: Queue,
    history: HistorySource,
    policy: Policy,
    batched: bool,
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
            batched: false,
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
            self.batched,
            false,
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
                    outcome: mash_silver::ingestion::Outcome::Applied,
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

#[test]
fn delivery_attachment_roots_sharing_and_masking_changes_recapture_unchanged_sources() {
    use crate::attachments::{Availability, Source};
    let mut fixture = Fixture::new();
    let files = fixture.root.path().join("files");
    std::fs::create_dir(&files).unwrap();
    let image = files.join("image.png");
    std::fs::write(&image, [137, 80, 78, 71]).unwrap();
    let text = "password=\"opaqueValue42\"";
    std::fs::write(&fixture.history.identity.path,serde_json::to_string(&serde_json::json!({
        "type":"event_msg","payload":{"type":"item_completed","turn_id":"turn","item":{
            "type":"UserMessage","id":"message","content":[{"type":"text","text":text},{"type":"local_image","path":image}]
        }}
    })).unwrap()).unwrap();
    fixture.age();
    let original = std::fs::read(&fixture.history.identity.path).unwrap();
    let modified = std::fs::metadata(&fixture.history.identity.path)
        .unwrap()
        .modified()
        .unwrap();
    fixture.policy.attachments.share_files = true;
    let mut previous = None;
    for (step, availability, masked) in [
        (0, Availability::NotAllowed, true),
        (1, Availability::Retained, true),
        (2, Availability::NotUploaded, true),
        (3, Availability::NotUploaded, false),
    ] {
        match step {
            1 => fixture.policy.attachments.allowed_roots = vec![files.clone()],
            2 => fixture.policy.attachments.share_files = false,
            3 => fixture.policy.redaction = crate::redaction::Policy::new(false),
            _ => {}
        }
        assert!(fixture.capture((step > 0).then_some(1)).state == SourceState::Uploaded);
        let commands = fixture.acknowledge();
        let stamp = commands
            .iter()
            .find_map(|command| match command {
                Command::BeginSource { stamp, .. } => Some(stamp.fingerprint.clone()),
                _ => None,
            })
            .unwrap();
        assert_ne!(previous.as_ref(), Some(&stamp));
        previous = Some(stamp);
        let messages = commands
            .iter()
            .find_map(|command| match command {
                Command::AppendMessages { messages, .. } => Some(messages),
                _ => None,
            })
            .unwrap();
        let Source::Retained { metadata } = &messages[0].attachments[0] else {
            panic!("retained metadata")
        };
        assert_eq!(metadata.availability, availability);
        assert_eq!(messages[0].content.contains("opaqueValue42"), !masked);
        assert_eq!(
            commands
                .iter()
                .filter(|command| matches!(command, Command::AppendAttachment { .. }))
                .count(),
            usize::from(step == 1)
        );
        assert!(fixture.capture(None).state == SourceState::Unchanged);
        fixture.acknowledge();
    }
    assert_eq!(
        std::fs::read(&fixture.history.identity.path).unwrap(),
        original
    );
    assert_eq!(
        std::fs::metadata(&fixture.history.identity.path)
            .unwrap()
            .modified()
            .unwrap(),
        modified
    );
}

#[cfg(unix)]
#[test]
fn delivery_unchanged_source_joins_a_batch_without_reading_or_queueing() {
    use std::os::unix::fs::PermissionsExt;
    let mut fixture = Fixture::new();
    assert!(fixture.capture(None).state == SourceState::Uploaded);
    fixture.acknowledge();
    let checkpoints = fixture.queue.state.checkpoints.clone();
    fixture.batched = true;
    // Reading the transcript now fails: an unchanged source must not be read.
    let path = fixture.history.identity.path.clone();
    let mode = std::fs::metadata(&path).unwrap().permissions();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let outcome = fixture.capture(None);
    std::fs::set_permissions(&path, mode).unwrap();
    assert!(outcome.state == SourceState::Unchanged);
    assert!(!outcome.enqueued);
    let observation = outcome.observation.unwrap();
    assert_eq!(
        Some(&observation.stamp),
        checkpoints.values().next(),
        "the batch carries the checkpointed stamp"
    );
    assert!(fixture.queue.front().unwrap().is_none());
    assert_eq!(fixture.queue.state.checkpoints, checkpoints);
}

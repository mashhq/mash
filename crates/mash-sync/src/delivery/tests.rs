use super::*;

fn command(scan: &str) -> Command {
    Command::FinishScan {
        scan: scan.into(),
        complete: true,
    }
}

fn receipt(upload: &Upload) -> Receipt {
    Receipt {
        instance: upload.instance.clone(),
        sequence: upload.sequence,
        digest: upload.digest.clone(),
        history_revision: 10,
        outcome: Outcome::Applied,
    }
}

fn checkpoint() -> Checkpoint {
    Checkpoint {
        source: Source {
            provider: crate::provider::Provider::Codex,
            key: "a".repeat(64),
        },
        stamp: Stamp {
            size_bytes: 10,
            modified_ns: 20,
            fingerprint: "fingerprint".into(),
            interpretation_version: mash_silver::certificate::INTERPRETATION_VERSION,
        },
    }
}

#[test]
fn delivery_queue_recovers_unknown_upload_and_advances_only_matching_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    queue
        .enqueue([Ok(command("first")), Ok(command("second"))], None)
        .unwrap();
    let first = queue.front().unwrap().unwrap();
    drop(queue);
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    let recovered = queue.front().unwrap().unwrap();
    assert_eq!(first.digest, recovered.digest);
    assert_eq!(first.sequence, recovered.sequence);
    let mut wrong = receipt(&first);
    wrong.digest = "0".repeat(64);
    assert!(queue.acknowledge(&wrong).is_err());
    assert_eq!(queue.front().unwrap().unwrap().sequence, 1);
    queue.acknowledge(&receipt(&first)).unwrap();
    queue.acknowledge(&receipt(&first)).unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 2);
    let second = queue.front().unwrap().unwrap();
    queue.acknowledge(&receipt(&second)).unwrap();
    assert!(queue.front().unwrap().is_none());
    assert_eq!(
        durable::directories(dir.path()).unwrap(),
        Vec::<PathBuf>::new()
    );
}

#[test]
fn delivery_checkpoint_follows_source_acknowledgement() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    let checkpoint = checkpoint();
    queue
        .enqueue(
            [Ok(Command::ObserveSource {
                scan: "scan".into(),
                source: checkpoint.source.clone(),
                stamp: checkpoint.stamp.clone(),
            })],
            Some(checkpoint.clone()),
        )
        .unwrap();
    assert!(!queue.checkpoint_matches(&checkpoint.source, &checkpoint.stamp));
    let upload = queue.front().unwrap().unwrap();
    queue.acknowledge(&receipt(&upload)).unwrap();
    drop(queue);
    let queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert!(queue.checkpoint_matches(&checkpoint.source, &checkpoint.stamp));
    assert!(queue.front().unwrap().is_none());
}

#[test]
fn delivery_crash_after_state_commit_cleans_acknowledged_payload() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    queue.enqueue([Ok(command("first"))], None).unwrap();
    let upload = queue.front().unwrap().unwrap();
    queue.fail_after_state_commit = true;
    assert!(queue.acknowledge(&receipt(&upload)).is_err());
    drop(queue);
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert!(queue.front().unwrap().is_none());
    assert_eq!(
        durable::directories(dir.path()).unwrap(),
        Vec::<PathBuf>::new()
    );
    queue.enqueue([Ok(command("next"))], None).unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 2);
}

#[test]
fn delivery_rejected_source_receipt_survives_crash_without_advancing_source_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    let checkpoint = checkpoint();
    let metadata = mash_silver::ingestion::Chat {
        delivery: None,
        id: "chat".into(),
        source_session: None,
        title: None,
        project: None,
        main_project: None,
        repository: None,
        created_at: None,
        updated_at: None,
        subagent: None,
        ssh_copy: false,
        started: mash_model::chat_start::ChatStart::default(),
        enrichment: mash_silver::enrichment::Evidence {
            version: mash_silver::enrichment::VERSION,
            title: None,
            project: None,
            repository: None,
            timestamps: Some(mash_silver::enrichment::Timestamps {
                created_at: None,
                updated_at: None,
            }),
        },
    };
    queue
        .enqueue(
            [
                Ok(Command::BeginSource {
                    base: None,
                    scan: "scan".into(),
                    attempt: "attempt".into(),
                    source: checkpoint.source.clone(),
                    stamp: checkpoint.stamp.clone(),
                    chat: Box::new(metadata),
                }),
                Ok(Command::CommitSource {
                    attempt: "attempt".into(),
                    messages: 0,
                }),
            ],
            Some(checkpoint.clone()),
        )
        .unwrap();
    let first = queue.front().unwrap().unwrap();
    queue.acknowledge(&receipt(&first)).unwrap();
    let commit = queue.front().unwrap().unwrap();
    let mut rejected = receipt(&commit);
    rejected.outcome = Outcome::Rejected {
        message: "conflicting source contribution".into(),
    };
    queue.fail_after_state_commit = true;
    assert!(queue.acknowledge(&rejected).is_err());
    drop(queue);
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    assert!(queue.front().unwrap().is_none());
    assert!(!queue.checkpoint_matches(&checkpoint.source, &checkpoint.stamp));
    queue.acknowledge(&rejected).unwrap();
    assert!(queue.acknowledge(&receipt(&commit)).is_err());
    queue.enqueue([Ok(command("completed"))], None).unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 3);
}

#[test]
fn delivery_capture_failure_never_publishes_partial_job() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert!(
        queue
            .enqueue(
                [Ok(command("first")), Err(AppError::source_changed())],
                None
            )
            .is_err()
    );
    assert!(queue.front().unwrap().is_none());
    assert_eq!(
        durable::directories(dir.path()).unwrap(),
        Vec::<PathBuf>::new()
    );
    queue.enqueue([Ok(command("complete"))], None).unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 1);
}

#[test]
fn delivery_queue_rejects_another_target_concurrent_writer_and_mismatched_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    assert!(Queue::open(dir.path(), "target").is_err());
    let checkpoint = checkpoint();
    assert!(
        queue
            .enqueue([Ok(command("scan"))], Some(checkpoint))
            .is_err()
    );
    assert!(queue.front().unwrap().is_none());
    drop(queue);
    assert!(Queue::open(dir.path(), "other-target").is_err());
}

#[test]
fn delivery_import_guard_preserves_pending_and_acknowledged_work() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    queue.require_pristine().unwrap();
    queue.enqueue([Ok(command("first"))], None).unwrap();
    let first = queue.front().unwrap().unwrap();
    assert!(queue.require_pristine().is_err());
    assert_eq!(queue.front().unwrap().unwrap().digest, first.digest);
    queue
        .acknowledge(&Receipt {
            instance: first.instance,
            sequence: first.sequence,
            digest: first.digest,
            history_revision: 1,
            outcome: Outcome::Applied,
        })
        .unwrap();
    assert!(queue.front().unwrap().is_none());
    assert!(queue.require_pristine().is_err());
    drop(queue);
    let reopened = Queue::open(dir.path(), "target").unwrap();
    assert!(reopened.require_pristine().is_err());
}

proptest::proptest! {
    #![proptest_config(proptest::test_runner::Config::with_cases(16))]
    #[test]
    fn delivery_restarts_and_rejected_receipts_preserve_command_order(restarts in proptest::collection::vec(proptest::bool::ANY, 1..12)) {
        let dir = tempfile::tempdir().unwrap();
        let mut queue = Queue::open(dir.path(), "target").unwrap();
        let commands = (0..restarts.len()).map(|index| Ok(command(&format!("scan-{index}"))));
        queue.enqueue(commands, None).unwrap();
        for (index, restart) in restarts.iter().enumerate() {
            if *restart {
                drop(queue);
                queue = Queue::open(dir.path(), "target").unwrap();
            }
            let upload = queue.front().unwrap().unwrap();
            proptest::prop_assert_eq!(upload.sequence, index as u64 + 1);
            let mut wrong = receipt(&upload);
            wrong.sequence += 1;
            proptest::prop_assert!(queue.acknowledge(&wrong).is_err());
            proptest::prop_assert_eq!(queue.front().unwrap().unwrap().sequence, upload.sequence);
            queue.acknowledge(&receipt(&upload)).unwrap();
        }
        proptest::prop_assert!(queue.front().unwrap().is_none());
    }
}

#[test]
fn a_queue_about_an_earlier_history_database_is_replaced_when_opened() {
    let directory = tempfile::tempdir().unwrap();
    let queue = directory.path().join("ingestion");
    let earlier = Queue::open(&queue, "target").unwrap();
    let instance = earlier.instance().to_owned();
    drop(earlier);
    // What a release before the field left: no generation, uploads recorded,
    // a job still queued.
    let path = queue.join("state.json");
    let mut state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let fields = state.as_object_mut().unwrap();
    assert_eq!(fields.remove("generation"), Some(GENERATION.into()));
    fields.insert("acknowledged".into(), 10.into());
    fields.insert("history_revision".into(), 2.into());
    std::fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
    std::fs::create_dir(queue.join("job-00000000000000000011")).unwrap();
    // Nothing reads it as this database's record.
    assert_eq!(status::instance(&queue, "target").unwrap(), None);
    assert!(status::inspect(&queue).unwrap().is_none());

    let replaced = Queue::open(&queue, "target").unwrap();
    assert_ne!(replaced.instance(), instance);
    replaced.require_pristine().unwrap();
    assert!(!queue.join("job-00000000000000000011").exists());
    let replaced_instance = replaced.instance().to_owned();
    drop(replaced);
    // A queue of this generation is kept.
    assert_eq!(
        Queue::open(&queue, "target").unwrap().instance(),
        replaced_instance
    );
    assert!(status::inspect(&queue).unwrap().is_some());
}

#[test]
fn delivery_status_counts_sources_an_earlier_release_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    for key in ["a", "b", "c"] {
        let mut checkpoint = checkpoint();
        checkpoint.source.key = key.repeat(64);
        queue
            .enqueue(
                [Ok(Command::ObserveSource {
                    scan: "scan".into(),
                    source: checkpoint.source.clone(),
                    stamp: checkpoint.stamp.clone(),
                })],
                Some(checkpoint),
            )
            .unwrap();
        let upload = queue.front().unwrap().unwrap();
        queue.acknowledge(&receipt(&upload)).unwrap();
    }
    assert_eq!(inspect(dir.path()).unwrap().unwrap().reread_sources, 0);
    // As an upgrade leaves them: two read by the earlier release's rules.
    for stamp in queue.state.checkpoints.values_mut().take(2) {
        stamp.interpretation_version -= 1;
    }
    write(&dir.path().join("state.json"), &queue.state).unwrap();
    assert_eq!(inspect(dir.path()).unwrap().unwrap().reread_sources, 2);
}

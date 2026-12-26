use super::*;

mod receipt_batch;
mod seal_group;

impl Interrupt {
    /// Fail at `at`, as a process stopping there would: a transaction not
    /// yet committed rolls back with its connection.
    fn failing(at: Boundary) -> Self {
        Self(Some(Box::new(move |boundary| {
            if boundary == at {
                Err(AppError::internal("simulated interruption"))
            } else {
                Ok(())
            }
        })))
    }
}

impl Queue {
    /// Every source checkpoint, by source.
    pub(crate) fn checkpoints(&self) -> std::collections::BTreeMap<String, Stamp> {
        let mut statement = self
            .connection
            .prepare("SELECT source, stamp FROM checkpoints")
            .unwrap();
        statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .map(|row| {
                let (source, stamp) = row.unwrap();
                (source, serde_json::from_str(&stamp).unwrap())
            })
            .collect()
    }

    /// Record every checkpoint as read under `version`'s rules.
    pub(crate) fn read_checkpoints_under(&self, version: u32) {
        self.connection
            .execute(
                "UPDATE checkpoints SET stamp = json_set(stamp, '$.interpretation_version', ?1)",
                [version],
            )
            .unwrap();
    }
}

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
            interpretation_version: mash_ingest::certificate::interpretation_version(
                crate::provider::Provider::Codex,
            ),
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
            Some(&checkpoint),
        )
        .unwrap();
    assert!(
        !queue
            .checkpoint_matches(&checkpoint.source, &checkpoint.stamp)
            .unwrap()
    );
    let upload = queue.front().unwrap().unwrap();
    queue.acknowledge(&receipt(&upload)).unwrap();
    drop(queue);
    let queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert!(
        queue
            .checkpoint_matches(&checkpoint.source, &checkpoint.stamp)
            .unwrap()
    );
    assert!(queue.front().unwrap().is_none());
}

#[test]
fn delivery_interrupted_acknowledgement_keeps_the_command_and_a_committed_one_removes_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    queue.enqueue([Ok(command("first"))], None).unwrap();
    let upload = queue.front().unwrap().unwrap();
    queue.interrupt = Interrupt::failing(Boundary::Acknowledging);
    assert!(queue.acknowledge(&receipt(&upload)).is_err());
    drop(queue);
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert_eq!(queue.front().unwrap().unwrap().digest, upload.digest);
    queue.interrupt = Interrupt::failing(Boundary::Acknowledged);
    assert!(queue.acknowledge(&receipt(&upload)).is_err());
    drop(queue);
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert!(queue.front().unwrap().is_none());
    // The receipt replayed after the interruption is the one recorded.
    queue.acknowledge(&receipt(&upload)).unwrap();
    queue.enqueue([Ok(command("next"))], None).unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 2);
}

#[test]
fn delivery_interrupted_seal_leaves_no_job() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    queue.interrupt = Interrupt::failing(Boundary::Sealing);
    assert!(queue.enqueue([Ok(command("first"))], None).is_err());
    assert!(queue.front().unwrap().is_none());
    drop(queue);
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert!(queue.front().unwrap().is_none());
    queue.require_pristine().unwrap();
    queue.enqueue([Ok(command("again"))], None).unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 1);
}

#[test]
fn delivery_rejected_source_receipt_survives_crash_without_advancing_source_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    let checkpoint = checkpoint();
    let metadata = mash_ingest::ingestion::Chat {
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
        enrichment: mash_ingest::enrichment::Evidence {
            version: mash_ingest::enrichment::VERSION,
            title: None,
            project: None,
            repository: None,
            timestamps: Some(mash_ingest::enrichment::Timestamps {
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
            Some(&checkpoint),
        )
        .unwrap();
    let first = queue.front().unwrap().unwrap();
    queue.acknowledge(&receipt(&first)).unwrap();
    let commit = queue.front().unwrap().unwrap();
    let mut rejected = receipt(&commit);
    rejected.outcome = Outcome::Rejected {
        message: "conflicting source contribution".into(),
    };
    queue.interrupt = Interrupt::failing(Boundary::Acknowledged);
    assert!(queue.acknowledge(&rejected).is_err());
    drop(queue);
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    assert!(queue.front().unwrap().is_none());
    assert!(
        !queue
            .checkpoint_matches(&checkpoint.source, &checkpoint.stamp)
            .unwrap()
    );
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
            .enqueue([Ok(command("scan"))], Some(&checkpoint))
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
                Some(&checkpoint),
            )
            .unwrap();
        let upload = queue.front().unwrap().unwrap();
        queue.acknowledge(&receipt(&upload)).unwrap();
    }
    assert_eq!(inspect(dir.path()).unwrap().unwrap().reread_sources, 0);
    // As an upgrade leaves them: two read by the earlier release's rules.
    let mut stamp = checkpoint().stamp;
    stamp.interpretation_version -= 1;
    queue
        .connection
        .execute(
            "UPDATE checkpoints SET stamp = ?1 WHERE source IN (SELECT source FROM checkpoints LIMIT 2)",
            [store::json(&stamp).unwrap()],
        )
        .unwrap();
    assert_eq!(inspect(dir.path()).unwrap().unwrap().reread_sources, 2);
    assert!(
        queue
            .needs_reinterpretation(&checkpoint().source, "")
            .unwrap()
    );
}

#[test]
fn delivery_database_syncs_every_commit_and_returns_drained_pages() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "target").unwrap();
    let pragma = |name: &str| -> i64 {
        queue
            .connection
            .pragma_query_value(None, name, |row| row.get(0))
            .unwrap()
    };
    // FULL, INCREMENTAL, and the write-ahead log's size limit.
    assert_eq!((pragma("synchronous"), pragma("auto_vacuum")), (2, 2));
    assert_eq!(pragma("journal_size_limit"), 64 * 1024 * 1024);
    let mode: String = queue
        .connection
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    // About 1.2 MB of commands, drained without syncs to keep the test quick.
    queue
        .connection
        .pragma_update(None, "synchronous", "OFF")
        .unwrap();
    let commands = (0..1000).map(|index| Ok(command(&format!("{index:01000}"))));
    queue.enqueue(commands, None).unwrap();
    while let Some(upload) = queue.front().unwrap() {
        queue.acknowledge(&receipt(&upload)).unwrap();
    }
    let pragma = |name: &str| -> i64 {
        queue
            .connection
            .pragma_query_value(None, name, |row| row.get(0))
            .unwrap()
    };
    assert_eq!(pragma("freelist_count"), 0);
    assert!(pragma("page_count") < 64, "{}", pragma("page_count"));
}

mod crash;
mod legacy;

use super::*;

#[test]
fn delivery_batch_rolls_back_late_mismatch_and_recovers_all_receipts_at_commit() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    let mut second = checkpoint();
    second.source.key = "b".repeat(64);
    let checkpoints = [checkpoint(), second];
    for checkpoint in &checkpoints {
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
    }
    let batch = queue.batch().unwrap();
    let receipts: Vec<_> = batch.uploads.iter().map(receipt).collect();
    let mut wrong = receipts.clone();
    wrong[1].history_revision -= 1;
    assert!(queue.acknowledge_sent(&batch.uploads, &wrong).is_err());
    assert!(queue.checkpoints().is_empty());
    assert_eq!(queue.front().unwrap().unwrap().sequence, 1);

    queue.interrupt = Interrupt::failing(Boundary::Acknowledging);
    assert!(queue.acknowledge_sent(&batch.uploads, &receipts).is_err());
    drop(queue);
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert!(queue.checkpoints().is_empty());
    let recovered = queue.batch().unwrap();
    assert_eq!(
        recovered.uploads.iter().map(receipt).collect::<Vec<_>>(),
        receipts
    );

    queue.interrupt = Interrupt::failing(Boundary::Acknowledged);
    assert!(
        queue
            .acknowledge_sent(&recovered.uploads, &receipts)
            .is_err()
    );
    drop(queue);
    let queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    assert!(queue.front().unwrap().is_none());
    assert_eq!(queue.delivery.acknowledged, 2);
    for checkpoint in checkpoints {
        assert!(
            queue
                .checkpoint_matches(&checkpoint.source, &checkpoint.stamp)
                .unwrap()
        );
    }
}

#[test]
fn delivery_batch_reuses_drained_pages_until_the_pass_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    queue
        .connection
        .pragma_update(None, "synchronous", "OFF")
        .unwrap();
    let pragma = |queue: &Queue, name: &str| -> i64 {
        queue
            .connection
            .pragma_query_value(None, name, |row| row.get(0))
            .unwrap()
    };
    let mut peak_pages = None;
    for _ in 0..2 {
        queue
            .enqueue(
                (0..1000).map(|index| Ok(command(&format!("{index:01000}")))),
                None,
            )
            .unwrap();
        loop {
            let batch = queue.batch().unwrap();
            if batch.uploads.is_empty() {
                break;
            }
            let receipts: Vec<_> = batch.uploads.iter().map(receipt).collect();
            queue.acknowledge_sent(&batch.uploads, &receipts).unwrap();
        }
        assert!(pragma(&queue, "freelist_count") >= 256);
        let pages = pragma(&queue, "page_count");
        assert!(pages <= *peak_pages.get_or_insert(pages) + 4);
    }
    queue.reclaim_if_drained().unwrap();
    assert_eq!(pragma(&queue, "freelist_count"), 0);
    assert!(pragma(&queue, "page_count") < 64);
}

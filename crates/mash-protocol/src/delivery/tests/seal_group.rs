use super::*;

#[test]
fn a_seal_group_is_unavailable_until_commit_and_survives_reopen_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    queue.begin_seal_group().unwrap();
    queue.enqueue([Ok(command("first"))], None).unwrap();
    assert!(
        queue
            .enqueue(
                [Ok(command("partial")), Err(AppError::usage("read failed"))],
                None
            )
            .is_err()
    );
    queue.enqueue([Ok(command("second"))], None).unwrap();
    assert!(queue.front().is_err());
    assert!(queue.batch().is_err());
    queue.commit_seal_group().unwrap();
    drop(queue);
    let queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    let batch = queue.batch().unwrap();
    assert_eq!(batch.uploads.len(), 2);
    for (index, (upload, scan)) in batch.uploads.iter().zip(["first", "second"]).enumerate() {
        assert_eq!(upload.sequence, index as u64 + 1);
        assert!(
            matches!(&upload.command, Command::FinishScan {scan: id, complete: true} if id == scan)
        );
    }
}

#[test]
fn interruption_before_group_commit_leaves_each_source_unpublished() {
    let dir = tempfile::tempdir().unwrap();
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    queue.enqueue([Ok(command("durable"))], None).unwrap();
    queue.begin_seal_group().unwrap();
    for scan in ["first", "second"] {
        queue.enqueue([Ok(command(scan))], None).unwrap();
    }
    queue.interrupt = Interrupt::failing(Boundary::Sealing);
    assert!(queue.commit_seal_group().is_err());
    drop(queue);
    let mut queue = Queue::open(dir.path(), "endpoint-identity").unwrap();
    let durable = queue.front().unwrap().unwrap();
    assert_eq!(durable.sequence, 1);
    queue.acknowledge(&receipt(&durable)).unwrap();
    assert!(queue.front().unwrap().is_none());
    queue.enqueue([Ok(command("retry"))], None).unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 2);
}

//! A process killed at each boundary of the queue's durable steps, then the
//! queue reopened by another: SQLite's own recovery, not a rollback this
//! process performed.
use super::{command, receipt};
use crate::delivery::{Boundary, Interrupt, Queue, store};
use std::path::Path;

const ROOT: &str = "MASH_QUEUE_CRASH_ROOT";
const STEP: &str = "MASH_QUEUE_CRASH_STEP";

fn boundary(name: &str) -> Boundary {
    match name {
        "sealing" => Boundary::Sealing,
        "acknowledging" => Boundary::Acknowledging,
        "acknowledged" => Boundary::Acknowledged,
        "importing" => Boundary::Importing,
        _ => Boundary::Imported,
    }
}

/// Stops at the step's boundary until it is killed.
fn stop_at(root: &Path, at: Boundary) -> Interrupt {
    let ready = root.join("child-ready");
    Interrupt(Some(Box::new(move |boundary| {
        if boundary == at {
            std::fs::write(&ready, b"").unwrap();
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        }
        Ok(())
    })))
}

/// The child: one command acknowledged, then a second sealed and sent,
/// killed at its step; an import is killed as the queue opens. Only runs
/// when the parent test starts it.
#[test]
fn killed_queue_child() {
    let (Ok(root), Ok(step)) = (std::env::var(ROOT), std::env::var(STEP)) else {
        return;
    };
    let root = Path::new(&root);
    let directory = root.join("ingestion");
    let at = boundary(&step);
    let importing = matches!(at, Boundary::Importing | Boundary::Imported);
    let opening = if importing {
        stop_at(root, at)
    } else {
        Interrupt::default()
    };
    let mut queue = Queue::admit(&directory, "target", opening).unwrap();
    queue.enqueue([Ok(command("first"))], None).unwrap();
    let first = queue.front().unwrap().unwrap();
    queue.acknowledge(&receipt(&first)).unwrap();
    queue.interrupt = stop_at(root, at);
    queue.enqueue([Ok(command("second"))], None).unwrap();
    let second = queue.front().unwrap().unwrap();
    queue.acknowledge(&receipt(&second)).unwrap();
    unreachable!("the step {step} has no boundary");
}

fn kill_at(root: &Path, step: &str) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "delivery::tests::crash::killed_queue_child",
            "--nocapture",
        ])
        .env(ROOT, root)
        .env(STEP, step)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
    while !root.join("child-ready").exists() {
        assert!(
            child.try_wait().unwrap().is_none(),
            "the child ended before {step}"
        );
        assert!(std::time::Instant::now() < deadline, "no {step} in time");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn a_queue_killed_at_each_durable_boundary_reopens_at_its_last_commit() {
    // What the reopened queue sends next, what it acknowledged, and what
    // it acknowledged once one more command is sent.
    for (step, next, acknowledged, after) in [
        ("sealing", None, 1, 2),
        ("acknowledging", Some(2), 1, 3),
        ("acknowledged", None, 2, 3),
    ] {
        let root = tempfile::tempdir().unwrap();
        kill_at(root.path(), step);
        let directory = root.path().join("ingestion");
        let mut queue = Queue::open(&directory, "target").unwrap();
        let front = queue.front().unwrap();
        assert_eq!(front.map(|upload| upload.sequence), next, "{step}");
        assert_eq!(queue.delivery.acknowledged, acknowledged, "{step}");
        queue.enqueue([Ok(command("after"))], None).unwrap();
        while let Some(upload) = queue.front().unwrap() {
            queue.acknowledge(&receipt(&upload)).unwrap();
        }
        assert_eq!(queue.delivery.acknowledged, after, "{step}");
    }
}

#[test]
fn an_import_killed_before_or_after_its_commit_is_completed_by_the_next_open() {
    for step in ["importing", "imported"] {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("ingestion");
        std::fs::create_dir_all(&directory).unwrap();
        // A queue an earlier release left with nothing pending.
        std::fs::write(
            directory.join("state.json"),
            serde_json::to_vec(&serde_json::json!({
                "generation": crate::delivery::GENERATION, "target": "target",
                "instance": "2".repeat(64), "acknowledged": 9, "history_revision": 3,
                "last_digest": "d".repeat(64), "last_outcome": {"status": "applied"},
                "checkpoints": {},
            }))
            .unwrap(),
        )
        .unwrap();
        kill_at(root.path(), step);
        let holds =
            store::holds_queue(&rusqlite::Connection::open(store::path(&directory)).unwrap())
                .unwrap();
        assert_eq!(holds, step == "imported");
        assert!(directory.join("state.json").is_file(), "{step}");
        let queue = Queue::open(&directory, "target").unwrap();
        assert_eq!(queue.instance(), "2".repeat(64));
        assert_eq!(queue.delivery.acknowledged, 9);
        assert!(!directory.join("state.json").exists(), "{step}");
    }
}

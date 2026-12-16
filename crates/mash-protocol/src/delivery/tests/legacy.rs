//! Importing the directory an earlier release left, written here byte for
//! byte as that release wrote it.
use super::{checkpoint, command, receipt};
use crate::delivery::{
    Boundary, GENERATION, Interrupt, Queue, base::SourceBase, inspect, instance, store,
};
use mash_ingest::ingestion::{Command, Source, Upload};
use std::path::Path;

const INSTANCE: &str = "1111111111111111111111111111111111111111111111111111111111111111";

fn key(source: &Source) -> String {
    format!("{}:{}", source.provider.as_str(), source.key)
}

fn json(path: &Path, value: &serde_json::Value) {
    std::fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

fn base(messages: u64) -> SourceBase {
    SourceBase {
        interpretation_version: mash_ingest::certificate::interpretation_version(
            crate::provider::Provider::Codex,
        ),
        recipe: String::new(),
        messages,
        chain: vec!["a".repeat(64)],
        lineage: None,
    }
}

/// Three commands acknowledged, the first job's folder still there (a crash
/// before its removal); a source job 4..=6 half sent, with command 4's file
/// already removed; one base kept; an unpublished capture, an inbox report
/// and two stray temporary files.
fn earlier(directory: &Path) -> Vec<Upload> {
    let done = checkpoint();
    let mut pending = checkpoint();
    pending.source.key = "b".repeat(64);
    std::fs::create_dir_all(directory.join("job-00000000000000000001")).unwrap();
    json(
        &directory.join("job-00000000000000000001/job.json"),
        &serde_json::json!({"first": 1, "last": 3, "bytes": 30, "checkpoint": done}),
    );
    json(
        &directory.join("state.json"),
        &serde_json::json!({
            "generation": GENERATION, "target": "target", "instance": INSTANCE,
            "acknowledged": 4, "history_revision": 7, "last_digest": "d".repeat(64),
            "last_outcome": {"status": "applied"},
            "checkpoints": {key(&done.source): done.stamp},
        }),
    );
    let hash = blake3::hash(key(&done.source).as_bytes()).to_hex();
    json(
        &directory.join(format!("base-{hash}.json")),
        &serde_json::to_value(base(12)).unwrap(),
    );
    let job = directory.join("job-00000000000000000004");
    std::fs::create_dir_all(&job).unwrap();
    json(
        &job.join("job.json"),
        &serde_json::json!({"first": 4, "last": 6, "bytes": 300, "checkpoint": pending, "base": base(20)}),
    );
    let uploads: Vec<Upload> = [5, 6]
        .into_iter()
        .map(|sequence| {
            let command = if sequence == 6 {
                Command::ObserveSource {
                    scan: "scan".into(),
                    source: pending.source.clone(),
                    stamp: pending.stamp.clone(),
                }
            } else {
                command("scan")
            };
            Upload::new(INSTANCE.into(), sequence, command).unwrap()
        })
        .collect();
    for upload in &uploads {
        std::fs::write(
            job.join(format!("{:020}.json", upload.sequence)),
            serde_json::to_vec(upload).unwrap(),
        )
        .unwrap();
    }
    std::fs::create_dir_all(directory.join(".capture-x")).unwrap();
    std::fs::create_dir_all(directory.join("inbox-reports")).unwrap();
    std::fs::write(directory.join("inbox-reports/reference.json"), b"{}").unwrap();
    std::fs::write(directory.join("inbox-reports/.tmpAbCdEf"), b"{}").unwrap();
    std::fs::write(directory.join(".tmp9s9NS5"), b"{\"checkpoints\":").unwrap();
    std::fs::write(directory.join("writer.lock"), b"").unwrap();
    uploads
}

fn leftovers(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with(store::FILE) && name != "writer.lock")
        .collect();
    names.sort();
    names
}

fn assert_imported(directory: &Path, uploads: &[Upload]) {
    let mut queue = Queue::open(directory, "target").unwrap();
    assert_eq!(leftovers(directory), ["inbox-reports"]);
    assert!(!directory.join("inbox-reports/.tmpAbCdEf").exists());
    assert_eq!(queue.instance(), INSTANCE);
    let done = checkpoint();
    assert!(queue.checkpoint_matches(&done.source, &done.stamp).unwrap());
    assert_eq!(queue.base(&done.source).unwrap().messages, 12);
    let status = inspect(directory).unwrap().unwrap();
    assert_eq!(
        (
            status.pending_commands,
            status.pending_sources,
            status.acknowledged
        ),
        (2, 1, 4)
    );
    for upload in uploads {
        let front = queue.front().unwrap().unwrap();
        assert_eq!(
            (front.sequence, &front.digest),
            (upload.sequence, &upload.digest)
        );
        queue.acknowledge(&receipt(&front)).unwrap();
    }
    assert!(queue.front().unwrap().is_none());
    let mut pending = checkpoint();
    pending.source.key = "b".repeat(64);
    assert!(
        queue
            .checkpoint_matches(&pending.source, &pending.stamp)
            .unwrap()
    );
    queue.enqueue([Ok(command("next"))], None).unwrap();
    assert_eq!(queue.front().unwrap().unwrap().sequence, 7);
}

#[test]
fn an_earlier_queue_is_imported_with_its_pending_jobs_checkpoints_and_bases() {
    let directory = tempfile::tempdir().unwrap();
    let uploads = earlier(directory.path());
    // Before the import, status and joining read the earlier files.
    let status = inspect(directory.path()).unwrap().unwrap();
    assert_eq!((status.pending_commands, status.acknowledged), (2, 4));
    assert_eq!(
        instance(directory.path(), "target").unwrap().as_deref(),
        Some(INSTANCE)
    );
    assert_imported(directory.path(), &uploads);
}

#[test]
fn an_interrupted_import_keeps_the_earlier_files_until_the_database_holds_the_queue() {
    for boundary in [Boundary::Importing, Boundary::Imported] {
        let directory = tempfile::tempdir().unwrap();
        let uploads = earlier(directory.path());
        assert!(Queue::admit(directory.path(), "target", Interrupt::failing(boundary)).is_err());
        assert!(
            directory.path().join("state.json").is_file(),
            "{boundary:?}"
        );
        assert!(
            directory.path().join("job-00000000000000000004").is_dir(),
            "{boundary:?}"
        );
        assert_imported(directory.path(), &uploads);
    }
}

/// A change to the earlier files that leaves them impossible to send.
type Change = fn(&Path);

#[test]
fn an_earlier_queue_that_cannot_be_sent_is_refused_and_left_unchanged() {
    let cases: [(&str, Change); 4] = [
        ("another target", |directory| {
            let path = directory.join("state.json");
            let text = std::fs::read_to_string(&path).unwrap();
            let changed = text.replace("\"target\":\"target\"", "\"target\":\"other\"");
            assert_ne!(changed, text);
            std::fs::write(&path, changed).unwrap();
        }),
        ("a missing command", |directory| {
            std::fs::remove_file(
                directory.join("job-00000000000000000004/00000000000000000006.json"),
            )
            .unwrap();
        }),
        ("a sequence gap", |directory| {
            std::fs::remove_dir_all(directory.join("job-00000000000000000001")).unwrap();
            let path = directory.join("state.json");
            let text = std::fs::read_to_string(&path).unwrap();
            let changed = text.replace("\"acknowledged\":4", "\"acknowledged\":2");
            assert_ne!(changed, text);
            std::fs::write(&path, changed).unwrap();
        }),
        ("jobs without their state", |directory| {
            std::fs::remove_file(directory.join("state.json")).unwrap();
        }),
    ];
    for (case, change) in cases {
        let directory = tempfile::tempdir().unwrap();
        earlier(directory.path());
        change(directory.path());
        let before = leftovers(directory.path());
        let error = Queue::open(directory.path(), "target")
            .err()
            .unwrap_or_else(|| panic!("{case} was imported"));
        assert!(!error.error.message.is_empty(), "{case}");
        assert_eq!(leftovers(directory.path()), before, "{case}");
        let database = rusqlite::Connection::open(store::path(directory.path())).unwrap();
        assert!(!store::holds_queue(&database).unwrap(), "{case}");
    }
}

#[test]
fn a_queue_about_an_earlier_history_database_is_replaced_when_opened() {
    let directory = tempfile::tempdir().unwrap();
    earlier(directory.path());
    // What a release before the field left: no generation.
    let path = directory.path().join("state.json");
    let mut state: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    state.as_object_mut().unwrap().remove("generation");
    json(&path, &state);
    // Nothing reads it as this database's record.
    assert_eq!(instance(directory.path(), "target").unwrap(), None);
    assert!(inspect(directory.path()).unwrap().is_none());

    let replaced = Queue::open(directory.path(), "target").unwrap();
    assert_ne!(replaced.instance(), INSTANCE);
    replaced.require_pristine().unwrap();
    assert!(replaced.base(&checkpoint().source).is_none());
    assert_eq!(leftovers(directory.path()), ["inbox-reports"]);
    let replaced_instance = replaced.instance().to_owned();
    drop(replaced);
    // A queue of this generation is kept.
    assert_eq!(
        Queue::open(directory.path(), "target").unwrap().instance(),
        replaced_instance
    );
    assert!(inspect(directory.path()).unwrap().is_some());
}

use super::*;
mod boundaries;
mod lifecycle;
mod reference;
use mash_protocol::{analytics::Scalar, insights::reports::Period};
use std::{
    sync::{
        Arc, Barrier,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 256 * 1024 * 1024,
    }
}
fn definition(name: &str) -> Definition {
    serde_json::from_value(serde_json::json!({"name":name,"sql":"SELECT 1"})).unwrap()
}
fn code(error: Error) -> &'static str {
    match error {
        Error::Work(_) => "work",
        Error::Io(error) => {
            let _ = error.kind();
            "io"
        }
        Error::InvalidId => "invalid_report_id",
        Error::InvalidReport(message) => {
            assert_ne!(message, "");
            "invalid_report"
        }
        Error::InvalidDefinition(message) => {
            assert_ne!(message, "");
            "invalid_definition"
        }
        Error::Limit(message) => {
            assert_ne!(message, "");
            "report_limit"
        }
        Error::Revision => "report_revision",
        Error::Conflict => "report_conflict",
        Error::NotFound => "report_not_found",
        Error::LockTimeout => "lock_timeout",
    }
}

#[test]
fn saved_chart_lifecycle_persists_definitions_and_revision_checks_only() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let first = store
        .save(&definition("Messages"), None, None, &work)
        .unwrap();
    assert_eq!(first.id.len(), 32);
    assert_eq!(first.id.as_bytes()[12], b'4');
    let path = temp.path().join(format!("{}.json", first.id));
    let raw = std::fs::read(&path).unwrap();
    let disk: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    assert!(disk.get("result").is_none());
    assert!(disk.get("needs_refresh").is_none());
    let refreshed = store.refreshed_definition(&first.id, 1, &work).unwrap();
    assert!(!refreshed.needs_refresh);
    assert!(refreshed.result.is_none());
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    let reopened = store.get(&first.id, &work).unwrap();
    assert!(reopened.result.is_none());
    assert!(reopened.needs_refresh);
    let updated = store
        .save(&definition("New"), Some(&first.id), Some(1), &work)
        .unwrap();
    assert_eq!(updated.created_at, first.created_at);
    assert_eq!(updated.revision, 2);
    assert_eq!(
        code(store.refreshed_definition(&first.id, 1, &work).unwrap_err()),
        "report_conflict"
    );
    let duplicate = store.duplicate(&first.id, 2, "Copy", &work).unwrap();
    assert_ne!(duplicate.id, first.id);
    assert_eq!(duplicate.revision, 1);
    assert_eq!(duplicate.definition.name, "Copy");
    store.delete(&duplicate.id, 1, &work).unwrap();
    assert_eq!(
        code(
            store
                .refreshed_definition(&duplicate.id, 1, &work)
                .unwrap_err()
        ),
        "report_not_found"
    );
    assert_eq!(store.list(&work).unwrap().len(), 1);
}

#[test]
fn report_edits_have_one_cross_instance_winner() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let first = store
        .save(&definition("Original"), None, None, &work)
        .unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let mut tasks = Vec::new();
    for name in ["First", "Second"] {
        let directory = temp.path().to_path_buf();
        let barrier = barrier.clone();
        let id = first.id.clone();
        tasks.push(std::thread::spawn(move || {
            let signal = AtomicBool::new(false);
            let work = super::tests::work(&signal);
            let store = Store::open(&directory, &work).unwrap();
            barrier.wait();
            store
                .save(&definition(name), Some(&id), Some(1), &work)
                .map_or_else(code, |_| "saved")
        }));
    }
    let mut outcomes: Vec<_> = tasks.into_iter().map(|task| task.join().unwrap()).collect();
    outcomes.sort_unstable();
    assert_eq!(outcomes, ["report_conflict", "saved"]);
}

#[test]
fn original_saved_results_are_validated_but_never_adopted_as_current_caches() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    for algorithm in ["nmf", "lda"] {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../insights/tests/fixtures/legacy_python_{algorithm}_report.json"
        ));
        let original = std::fs::read(fixture).unwrap();
        let mut historical: Saved = serde_json::from_slice(&original).unwrap();
        let result = historical.result.take().unwrap();
        let path = temp.path().join(format!("{}.json", historical.id));
        std::fs::write(&path, &original).unwrap();
        let reopened = store.get(&historical.id, &work).unwrap();
        assert!(reopened.result.is_none());
        assert!(reopened.needs_refresh);
        let mut refreshed = store
            .refreshed_definition(&historical.id, historical.revision, &work)
            .unwrap();
        // Composition retains the actual original typed result without asking
        // the store to persist or clone it. The caller admits this allocation.
        refreshed.result = Some(result);
        assert!(!refreshed.needs_refresh);
        assert!(refreshed.result.is_some());
        assert_eq!(std::fs::read(path).unwrap(), original);
    }
}

#[test]
fn report_shape_retains_historical_algorithms_and_exact_period_limits() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for algorithm in ["nmf", "lda", "bertopic"] {
        let value: Definition = serde_json::from_value(serde_json::json!({"name":"Old","analysis":{"action":"topics","controls":{"topic_algorithm":algorithm}}})).unwrap();
        shape::definition(&value, &work).unwrap();
        assert_eq!(
            serde_json::to_value(&value).unwrap()["analysis"]["controls"]["topic_algorithm"],
            algorithm
        );
    }
    for days in [1, 36_500] {
        let mut value = definition("Period");
        value.period = Some(Period::Rolling { days });
        shape::definition(&value, &work).unwrap();
    }
    for days in [0, 36_501] {
        let mut value = definition("Period");
        value.period = Some(Period::Rolling { days });
        assert!(shape::definition(&value, &work).is_err());
    }
    for name in ["", " ", "\u{1c}\u{1f}", &"é".repeat(161)] {
        assert!(shape::name(name).is_err());
    }
    shape::name(&"é".repeat(160)).unwrap();
}

#[test]
fn report_capacity_cancellation_and_failed_write_preserve_old_bytes() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let first = store
        .save(&definition("Original"), None, None, &work)
        .unwrap();
    let path = temp.path().join(format!("{}.json", first.id));
    let original = std::fs::read(&path).unwrap();
    let mut value = definition("Large");
    value.name.reserve(100_000);
    value.nodes = Some(Vec::with_capacity(1000));
    let retained = bounds::definition(&value, &work).unwrap();
    assert!(retained > 124_000);
    assert!(matches!(
        bounds::definition(
            &value,
            &Work {
                max_bytes: retained - 1,
                ..work
            }
        ),
        Err(Error::Work(topics::Error::Budget))
    ));
    let mut huge = definition("Huge");
    huge.parameters
        .insert("body".to_owned(), Scalar::Text("x".repeat(MAX_BYTES)));
    assert_eq!(
        code(
            store
                .save(&huge, Some(&first.id), Some(1), &work)
                .unwrap_err()
        ),
        "report_limit"
    );
    assert_eq!(std::fs::read(&path).unwrap(), original);
    signal.store(true, Ordering::Relaxed);
    assert!(matches!(
        store.delete(&first.id, 1, &work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    signal.store(false, Ordering::Relaxed);
    assert!(matches!(
        store.list(&Work {
            deadline: Instant::now(),
            ..work
        }),
        Err(Error::Work(topics::Error::Deadline))
    ));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(
        std::fs::read_dir(temp.path())
            .unwrap()
            .filter_map(std::result::Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".tmp"))
            .count(),
        0
    );
}

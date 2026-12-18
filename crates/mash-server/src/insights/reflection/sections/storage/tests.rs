use super::*;
mod adoption;
mod boundaries;
mod lifecycle;
use serde::Deserialize;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Corpus {
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    name: String,
    raw: String,
    result: Option<serde_json::Value>,
}
fn corpus() -> Corpus {
    serde_json::from_str(include_str!("codec-goldens.json")).unwrap()
}
fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(60),
        cancelled,
        max_bytes: 64 * 1024 * 1024,
    }
}

#[test]
fn original_python_saved_section_decoding() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let cases = corpus().cases;
    assert_eq!(cases.len(), 24);
    for case in cases {
        match (codec::decode(case.raw.as_bytes(), &work), case.result) {
            (Ok(actual), Some(expected)) => {
                // Compare domain values through the existing shared wire:
                // unknown future icons use TopicIcon::Unknown, as they did in
                // the app before this migration. Their raw names aren't kept.
                let expected: mash_protocol::insights::document_sections::Saved =
                    serde_json::from_value(expected).unwrap();
                assert_eq!(
                    serde_json::to_value(actual).unwrap(),
                    serde_json::to_value(expected).unwrap(),
                    "{}",
                    case.name
                );
            }
            (Err(StorageError::Invalid(message)), None) => assert_ne!(message, ""),
            (actual, expected) => panic!("{}: actual={actual:?}, expected={expected:?}", case.name),
        }
    }
}

#[test]
fn section_decoding_obeys_request_budget_cancellation_and_deadline() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    let raw = corpus().cases.remove(0).raw;
    work.max_bytes = raw.len();
    assert!(matches!(
        codec::decode(raw.as_bytes(), &work),
        Err(StorageError::Work(topics::Error::Budget))
    ));
    work.max_bytes = 64 * 1024 * 1024;
    cancelled.store(true, Ordering::Relaxed);
    assert!(matches!(
        codec::decode(raw.as_bytes(), &work),
        Err(StorageError::Work(topics::Error::Cancelled))
    ));
    cancelled.store(false, Ordering::Relaxed);
    work.deadline = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
    assert!(matches!(
        codec::decode(raw.as_bytes(), &work),
        Err(StorageError::Work(topics::Error::Deadline))
    ));
}

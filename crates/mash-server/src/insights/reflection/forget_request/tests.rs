use super::*;
use std::time::Duration;

fn work(cancelled: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(5),
        cancelled,
        max_bytes: budget::DECODED_BYTES,
    }
}

#[test]
fn forget_request_matches_unchanged_python_model() {
    let corpus: serde_json::Value = serde_json::from_str(include_str!("goldens.json")).unwrap();
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    for case in corpus["cases"].as_array().unwrap() {
        let result = decode(case["raw"].as_str().unwrap().as_bytes(), &work);
        assert_eq!(
            result.is_ok(),
            case["accepted"].as_bool().unwrap(),
            "{}",
            case["name"]
        );
        if let Ok(input) = result {
            assert_eq!(
                serde_json::to_value(input.chats).unwrap(),
                case["chat_ids"],
                "{}",
                case["name"]
            );
            assert_eq!(
                serde_json::to_value(input.records).unwrap(),
                case["record_ids"],
                "{}",
                case["name"]
            );
        }
    }
}

#[test]
fn forget_request_respects_budget_cancel_deadline_and_escaped_strings() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    let body = br#"{"operation":"reflec\u0074ion_forget","chat_ids":["\ud83d\ude00"]}"#;
    let input = decode(body, &work).unwrap_or_else(|_| panic!("escaped request"));
    assert_eq!(input.chats, ["😀"]);
    work.max_bytes = 8;
    assert!(decode(body, &work).is_err());
    work.max_bytes = budget::DECODED_BYTES;
    work.deadline = Instant::now();
    assert!(decode(body, &work).is_err());
    work.deadline = Instant::now() + Duration::from_secs(5);
    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(decode(body, &work).is_err());
}

fn copies(root: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    use mash_protocol::insights::document_sections::Saved;
    let reflections = root.join("reflections");
    std::fs::create_dir_all(&reflections).unwrap();
    let facts = reflections.join("synthetic.facts.json");
    std::fs::write(&facts, b"synthetic private facts").unwrap();
    let corpus: serde_json::Value =
        serde_json::from_str(include_str!("../sections/storage/codec-goldens.json")).unwrap();
    let saved: Saved = serde_json::from_str(corpus["cases"][0]["raw"].as_str().unwrap()).unwrap();
    let sections = root.join("sections");
    std::fs::create_dir_all(&sections).unwrap();
    let section = sections.join("synthetic.json");
    std::fs::write(&section, serde_json::to_vec(&saved).unwrap()).unwrap();
    (facts, section)
}

#[tokio::test]
async fn forget_request_uses_existing_permit_and_only_authenticated_group() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join(blake3::hash(b"first").to_hex().as_str());
    let other = root.path().join(blake3::hash(b"other").to_hex().as_str());
    let removed = copies(&first);
    let retained = copies(&other);
    let cancelled = Arc::new(AtomicBool::new(false));
    let work = work(&cancelled);
    let capacity = crate::insights::capacity();
    let permit = capacity.clone().acquire_owned().await.unwrap();
    // Holding the other slot proves this operation never upgrades its slot.
    let second = capacity.clone().acquire_owned().await.unwrap();
    let input = decode(
        br#"{"operation":"reflection_forget","chat_ids":["web"]}"#,
        &work,
    )
    .unwrap_or_else(|_| panic!("valid request"));
    let answer = run(
        input,
        Some(root.path()),
        "first",
        permit,
        work.deadline,
        cancelled.clone(),
    )
    .await
    .unwrap_or_else(|error| panic!("{}", error.1.error.message));
    assert_eq!(
        mash_protocol::insights::forget::removed(&answer).unwrap(),
        2
    );
    assert!(!removed.0.exists());
    assert!(!removed.1.exists());
    assert!(retained.0.exists());
    assert!(retained.1.exists());
    assert_eq!(capacity.available_permits(), 1);
    drop(second);
}

#[test]
fn forget_request_without_storage_is_a_successful_empty_eviction() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let input = decode(
        br#"{"operation":"reflection_forget","record_ids":["record"]}"#,
        &work,
    )
    .unwrap_or_else(|_| panic!("valid request"));
    let answer = execute(&input, None, &work);
    assert_eq!(
        mash_protocol::insights::forget::removed(&answer).unwrap(),
        0
    );
}

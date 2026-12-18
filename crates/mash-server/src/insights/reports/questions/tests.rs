use super::*;
use mash_protocol::insights::questions::{Questions, SavedBy};
use serde_json::Value;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now() + Duration::from_secs(30),
        cancelled: signal,
        max_bytes: 128 * 1024 * 1024,
    }
}
fn question(id: char, phrase: &str) -> SavedQuestion {
    SavedQuestion {
        format_version: 1,
        id: id.to_string().repeat(32),
        phrasings: vec![phrase.to_owned()],
        saved_at: "2026-12-15T10:00:00Z".to_owned(),
        saved_by: SavedBy::Person,
    }
}
fn oracle() -> Value {
    serde_json::from_str(include_str!("oracles.json")).unwrap()
}

#[test]
fn released_question_shapes_normalization_and_legacy_lifecycle() {
    let reference = oracle();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    for case in reference["shapes"].as_array().unwrap() {
        let raw = serde_json::value::to_raw_value(&case["input"]).unwrap();
        let actual = decode(&raw, &work).ok();
        if case["expected"].is_null() {
            assert!(actual.is_none(), "{case}");
        } else {
            assert_eq!(
                serde_json::to_value(actual.unwrap()).unwrap(),
                case["expected"]
            );
        }
    }
    for case in reference["normalization"].as_array().unwrap() {
        assert_eq!(
            wording::normalized(case["input"].as_str().unwrap(), &work).unwrap(),
            case["expected"].as_str().unwrap()
        );
    }
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let legacy = &reference["lifecycle"]["legacy"];
    let path = store
        .directory
        .join(format!("{}.json", legacy["id"].as_str().unwrap()));
    let bytes = reference["lifecycle"]["legacy_bytes"]
        .as_str()
        .unwrap()
        .as_bytes();
    std::fs::write(&path, bytes).unwrap();
    for case in reference["lifecycle"]["actions"].as_array().unwrap() {
        let value = serde_json::from_value(case["input"].clone()).unwrap();
        assert_eq!(
            serde_json::to_value(store.save(&value, &work).unwrap()).unwrap(),
            case["saved"]
        );
        assert_eq!(
            serde_json::to_value(store.list(&work).unwrap()).unwrap(),
            case["listed"]
        );
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn question_quota_counts_damaged_files_but_dedup_precedes_conflict_and_quota() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let saved = store.save(&question('1', "Same?"), &work).unwrap();
    for index in 1..MAX_QUESTIONS {
        std::fs::write(
            store.directory.join(format!("{index:032x}.json")),
            b"broken",
        )
        .unwrap();
    }
    // The fixture must not overwrite the valid all-ones identifier.
    assert_eq!(store.list(&work).unwrap(), vec![saved.clone()]);
    assert_eq!(store.save(&question('1', " SAME!"), &work).unwrap(), saved);
    assert!(matches!(
        store.save(&question('1', "Different"), &work),
        Err(Error::Conflict)
    ));
    assert!(matches!(
        store.save(&question('2', "Different"), &work),
        Err(Error::Limit(_))
    ));
    store.delete(&saved.id, &work).unwrap();
    store.delete(&saved.id, &work).unwrap();
    assert_eq!(store.list(&work).unwrap(), Vec::<SavedQuestion>::new());
}

#[test]
fn question_damage_missing_io_and_symlinks_have_distinct_read_policies() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let saved = question('1', "Valid");
    std::fs::write(
        store.directory.join(format!("{}.json", "2".repeat(32))),
        serde_json::to_vec(&saved).unwrap(),
    )
    .unwrap();
    std::fs::write(
        store.directory.join("large.json"),
        vec![b' '; MAX_BYTES + 1],
    )
    .unwrap();
    assert_eq!(store.list(&work).unwrap(), Vec::<SavedQuestion>::new());
    let directory = store.directory.join("directory.json");
    std::fs::create_dir(&directory).unwrap();
    assert!(matches!(store.list(&work), Err(Error::Io(_))));
    std::fs::remove_dir(directory).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            temp.path().join("absent"),
            store.directory.join("linked.json"),
        )
        .unwrap();
        assert_eq!(store.list(&work).unwrap(), Vec::<SavedQuestion>::new());
    }
    assert!(matches!(
        store.delete("../bad", &work),
        Err(Error::InvalidId)
    ));
}

#[test]
fn question_work_and_actual_spare_capacities_are_admitted_before_writes() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let mut work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let mut value = question('1', "Question");
    value.saved_at.reserve(10000);
    value.phrasings.reserve(7);
    let bytes = retained_bytes(&value, &work).unwrap();
    let exact = Work {
        max_bytes: bytes,
        ..work
    };
    assert_eq!(retained_bytes(&value, &exact).unwrap(), bytes);
    assert!(bytes >= value.saved_at.capacity() + value.phrasings.capacity() * size_of::<String>());
    let incoming = Action::Save {
        question: Box::new(value.clone()),
    };
    validate(&incoming, &work).unwrap();
    validate(&Action::List, &work).unwrap();
    validate(
        &Action::Delete {
            id: value.id.clone(),
        },
        &work,
    )
    .unwrap();
    assert!(
        request_bytes(&incoming, &work).unwrap()
            >= size_of::<Action>() + size_of::<SavedQuestion>()
    );
    let mut response = Questions {
        questions: vec![value.clone()],
    };
    response.questions.reserve(7);
    assert!(
        response_bytes(&response, &work).unwrap()
            >= response.questions.capacity() * size_of::<SavedQuestion>()
    );
    work.max_bytes = bytes - 1;
    assert!(matches!(
        retained_bytes(&value, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
    assert!(matches!(
        store.save(&value, &work),
        Err(Error::Work(topics::Error::Budget))
    ));
    work.max_bytes = 128 * 1024 * 1024;
    signal.store(true, Ordering::Relaxed);
    assert!(matches!(
        store.list(&work),
        Err(Error::Work(topics::Error::Cancelled))
    ));
    signal.store(false, Ordering::Relaxed);
    work.deadline = Instant::now();
    assert!(matches!(
        store.save(&value, &work),
        Err(Error::Work(topics::Error::Deadline))
    ));
    assert!(!store.directory.join(format!("{}.json", value.id)).exists());
}

#[test]
fn question_read_work_failure_is_never_treated_as_a_damaged_record() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let value = question('1', "Kept");
    store.save(&value, &work).unwrap();
    let limited = Work {
        max_bytes: IO_SCRATCH + 16_000,
        ..work
    };
    assert!(matches!(
        store.list(&limited),
        Err(Error::Work(topics::Error::Budget))
    ));
    assert_eq!(store.list(&work).unwrap(), vec![value]);
}

#[test]
fn question_encoding_admits_borrowed_input_and_output_before_mutation() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let mut value = question('1', "Kept");
    value.saved_at = "x".repeat(40000);
    let limited = Work {
        max_bytes: IO_SCRATCH + 100_000,
        ..work
    };
    assert!(matches!(
        store.save(&value, &limited),
        Err(Error::Work(topics::Error::Budget))
    ));
    assert_eq!(store.list(&work).unwrap(), Vec::<SavedQuestion>::new());
    assert!(!store.directory.join(format!("{}.json", value.id)).exists());
}

#[test]
fn question_shared_responses_stay_additive_while_native_actions_are_strict() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let mut value = serde_json::to_value(question('1', "Kept")).unwrap();
    value["future"] = serde_json::json!({"field": true});
    let response: Questions =
        serde_json::from_value(serde_json::json!({"questions": [value], "future": true})).unwrap();
    assert_eq!(response.questions.len(), 1);
    let raw = serde_json::value::to_raw_value(
        &serde_json::json!({"action": "save", "question": response.questions[0]}),
    )
    .unwrap();
    assert!(matches!(
        decode_action(&raw, &work).unwrap(),
        Action::Save { .. }
    ));
    let raw =
        serde_json::value::to_raw_value(&serde_json::json!({"action": "list", "future": true}))
            .unwrap();
    assert!(decode_action(&raw, &work).is_err());
    let cases: Vec<Value> = serde_json::from_str(include_str!("actions.json")).unwrap();
    for case in cases {
        let raw = serde_json::value::to_raw_value(&case["input"]).unwrap();
        let actual = decode_action(&raw, &work);
        if case["expected"].is_null() {
            assert!(actual.is_err(), "{case}");
        } else {
            assert_eq!(
                serde_json::to_value(actual.unwrap()).unwrap(),
                case["expected"]
            );
        }
    }
}

#[test]
fn question_released_byte_limit_applies_to_reads_and_not_to_admitted_writes() {
    let reference: Value = serde_json::from_str(include_str!("boundaries.json")).unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let mut value = question('f', "Large timestamp");
    value.saved_by = SavedBy::Agent;
    value.saved_at =
        "z".repeat(usize::try_from(reference["saved_at_length"].as_u64().unwrap()).unwrap());
    assert_eq!(store.save(&value, &work).unwrap(), value);
    let path = store.directory.join(format!("{}.json", value.id));
    assert_eq!(
        std::fs::metadata(path).unwrap().len(),
        reference["file_bytes"].as_u64().unwrap()
    );
    assert_eq!(
        serde_json::to_value(store.list(&work).unwrap()).unwrap(),
        reference["listed"]
    );
}

#[test]
fn question_concurrent_same_wording_has_one_durable_identity() {
    let temp = tempfile::tempdir().unwrap();
    std::thread::scope(|scope| {
        let mut handles = Vec::new();
        for id in ['1', '2'] {
            let root = temp.path();
            handles.push(scope.spawn(move || {
                let signal = AtomicBool::new(false);
                let work = work(&signal);
                let store = Store::open(root, &work).unwrap();
                store.save(&question(id, "same"), &work).unwrap()
            }));
        }
        let left = handles.remove(0).join().unwrap();
        assert_eq!(left, handles.remove(0).join().unwrap());
    });
    let signal = AtomicBool::new(false);
    assert_eq!(
        Store::open(temp.path(), &work(&signal))
            .unwrap()
            .list(&work(&signal))
            .unwrap()
            .len(),
        1
    );
}

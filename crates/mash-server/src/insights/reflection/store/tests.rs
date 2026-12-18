use super::*;
mod boundaries;
mod codec;
mod retained;
use mash_protocol::insights::reflection::Period;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
struct Goldens {
    period: Period,
    initial: BTreeMap<String, String>,
    keys: Vec<Key>,
    scores_digest: String,
    after_delete: Vec<String>,
    forgotten_chat: String,
    forgotten_count: u64,
    after_forget: BTreeMap<String, String>,
    after_forget_digest: String,
}
#[derive(Deserialize)]
struct Key {
    name: String,
    nodes: Option<Vec<String>>,
    scope: Option<Scope>,
    period: Period,
    #[serde(rename = "key")]
    expected: String,
}
fn goldens() -> Goldens {
    serde_json::from_str(include_str!("goldens.json")).unwrap()
}
fn work(signal: &AtomicBool) -> Work<'_> {
    Work {
        deadline: Instant::now().checked_add(Duration::from_secs(30)).unwrap(),
        cancelled: signal,
        max_bytes: 128 * 1024 * 1024,
    }
}
fn seed(root: &Path) -> Store {
    let signal = AtomicBool::new(false);
    let store = Store::open(root, None, &work(&signal)).unwrap();
    for (name, raw) in goldens().initial {
        fs::write(store.directory.join(name), raw).unwrap();
    }
    store
}
fn names(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_str().unwrap().to_owned())
        .filter(|name| files::json(name))
        .collect();
    names.sort();
    names
}
fn period(work: &Work<'_>) -> Resolved {
    super::super::period::resolve(&goldens().period, work).unwrap()
}

#[test]
fn every_original_scoped_key_matches_without_losing_paid_monthly_identity() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let cases = goldens().keys;
    assert_eq!(cases.len(), 14);
    for case in cases {
        let period = super::super::period::resolve(&case.period, &work).unwrap();
        let store = Store::open(temporary.path(), case.scope, &work).unwrap();
        assert_eq!(
            key::key(case.nodes.as_deref(), &period, store.scope.as_ref(), &work).unwrap(),
            case.expected,
            "{}",
            case.name
        );
    }
}

#[test]
fn actual_original_files_read_and_native_writes_round_trip_without_score_byte_drift() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let reflection = store.get(None, &period, &work).unwrap().unwrap();
    let mut facts = store.facts(None, &period, &work).unwrap().unwrap();
    facts.stale_writeup = Some(StaleWriteup {
        saved_at: reflection.saved_at.clone(),
        stale_reason: mash_protocol::insights::reflection::StaleReason::HistoryChanged,
        writeup: reflection.writeup.clone(),
    });
    let scores = store.scores(None, &period, &work).unwrap().unwrap();
    assert_eq!(scores.digest, goldens().scores_digest);
    assert_eq!(
        store.scores_digest(None, &period, &work).unwrap().unwrap(),
        scores.digest
    );
    let scores_file: SavedScores = saved::decode(
        goldens()
            .initial
            .iter()
            .find(|(name, _)| name.ends_with(SCORES_SUFFIX))
            .unwrap()
            .1
            .as_bytes(),
    )
    .unwrap();
    assert_eq!(
        scores.pushback.scores.len(),
        scores_file.pushback.scores.len()
    );
    assert_eq!(
        store.save_scores(&scores_file, &work).unwrap(),
        goldens().scores_digest
    );
    store.save(&reflection, &work).unwrap();
    store.save_facts(&facts, &work).unwrap();
    assert_eq!(
        serde_json::to_value(store.get(None, &period, &work).unwrap()).unwrap(),
        serde_json::to_value(Some(reflection)).unwrap()
    );
    assert_eq!(
        serde_json::to_value(store.facts(None, &period, &work).unwrap()).unwrap(),
        serde_json::to_value(Some(facts)).unwrap()
    );
}

#[test]
fn actual_delete_and_forget_keep_unaffected_paid_work_and_clean_interrupted_text() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    store.delete(None, &period(&work), &work).unwrap();
    assert_eq!(names(&store.directory), goldens().after_delete);
    let store = seed(temporary.path());
    fs::write(store.directory.join(".report-interrupted"), "synthetic").unwrap();
    fs::write(store.directory.join(".tmp-interrupted"), "synthetic").unwrap();
    let reference = goldens();
    let chats = BTreeSet::from([reference.forgotten_chat.as_str()]);
    assert_eq!(
        forget(temporary.path(), &chats, &BTreeSet::new(), &work).unwrap(),
        reference.forgotten_count
    );
    assert_eq!(
        names(&store.directory),
        reference.after_forget.keys().cloned().collect::<Vec<_>>()
    );
    for (name, raw) in &reference.after_forget {
        assert_eq!(
            fs::read(store.directory.join(name)).unwrap(),
            raw.as_bytes()
        );
    }
    assert_eq!(
        store
            .scores_digest(None, &period(&work), &work)
            .unwrap()
            .unwrap(),
        reference.after_forget_digest
    );
    assert!(!store.directory.join(".report-interrupted").exists());
    assert!(!store.directory.join(".tmp-interrupted").exists());
}

#[test]
fn invalid_facts_remeasure_but_invalid_scores_and_writeups_fail() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    for suffix in [FACTS_SUFFIX, SCORES_SUFFIX, ".json"] {
        fs::write(store.path(None, &period, suffix, &work).unwrap(), b"broken").unwrap();
    }
    assert!(store.facts(None, &period, &work).unwrap().is_none());
    assert!(matches!(
        store.scores(None, &period, &work),
        Err(Error::InvalidReflection(_))
    ));
    assert!(matches!(
        store.get(None, &period, &work),
        Err(Error::InvalidReflection(_))
    ));
    let store = seed(temporary.path());
    let path = store.path(None, &period, ".json", &work).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    value["format_version"] = 1.into();
    fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(store.get(None, &period, &work).unwrap().is_none());
    value["format_version"] = 3.into();
    fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(matches!(
        store.get(None, &period, &work),
        Err(Error::InvalidReflection(_))
    ));
}

#[test]
fn legacy_missing_optional_fields_and_legacy_score_inputs_still_read() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temporary = tempfile::tempdir().unwrap();
    let store = seed(temporary.path());
    let period = period(&work);
    let path = store.path(None, &period, ".json", &work).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for field in ["records", "memory_fingerprint", "month_fingerprint"] {
        value.as_object_mut().unwrap().remove(field);
    }
    fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    let legacy = store.get(None, &period, &work).unwrap().unwrap();
    assert!(
        legacy.records.is_empty()
            && legacy.month_fingerprint.is_none()
            && legacy.memory_fingerprint.is_none()
    );
    let path = store.path(None, &period, SCORES_SUFFIX, &work).unwrap();
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for score in value["pushback"]["scores"].as_array_mut().unwrap() {
        score.as_object_mut().unwrap().remove("input");
    }
    fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(
        store
            .scores(None, &period, &work)
            .unwrap()
            .unwrap()
            .pushback
            .scores
            .iter()
            .all(|score| score.input.is_none())
    );
}

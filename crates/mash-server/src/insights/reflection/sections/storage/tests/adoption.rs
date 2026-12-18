use super::lifecycle::files;
use super::*;
use mash_protocol::insights::{
    document_sections::{Draft, ReportSectionKind as Kind},
    reflection::Via,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

#[derive(Deserialize)]
struct Corpus {
    adoption: Adoption,
}
#[derive(Deserialize)]
struct Adoption {
    scope_key: String,
    saved: store::SavedReflection,
    files: BTreeMap<String, String>,
}
fn adoption() -> Adoption {
    serde_json::from_str::<Corpus>(include_str!("../store-goldens.json"))
        .unwrap()
        .adoption
}
fn same_files(actual: BTreeMap<String, String>, expected: &BTreeMap<String, String>) {
    assert_eq!(
        actual.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (name, raw) in actual {
        let mut reference = serde_json::from_str::<serde_json::Value>(&expected[&name]).unwrap();
        // Existing shared Rust wire omits unset optional icons. A separate
        // unchanged-Python check proves all nine stored models decode equally.
        // Normalize only those null keys; every other field stays exact.
        omit_null_icons(&mut reference);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&raw).unwrap(),
            reference
        );
    }
}
fn omit_null_icons(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(fields) => {
            if fields.get("icon").is_some_and(serde_json::Value::is_null) {
                fields.remove("icon");
            }
            for value in fields.values_mut() {
                omit_null_icons(value);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                omit_null_icons(value);
            }
        }
        _ => {}
    }
}

#[test]
fn original_python_nine_paid_sections_adopt_idempotently_and_resume_missing_files() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let case = adoption();
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path(), &work).unwrap();
    store
        .adopt(&case.scope_key, case.saved.clone(), &work)
        .unwrap();
    same_files(files(&store.directory), &case.files);
    let before = files(&store.directory);
    store
        .adopt(&case.scope_key, case.saved.clone(), &work)
        .unwrap();
    assert_eq!(files(&store.directory), before);
    let path = store.path(&case.scope_key, Kind::Summary, &work).unwrap();
    let mut held = store.read(&path, &work).unwrap().unwrap();
    let Draft::Summary { headline, .. } = &mut held.content else {
        panic!("summary");
    };
    *headline = "Newer paid text".into();
    store.write(&path, held, &work).unwrap();
    let newer = fs::read(&path).unwrap();
    let topics = store.path(&case.scope_key, Kind::Topics, &work).unwrap();
    fs::remove_file(&topics).unwrap();
    store.adopt(&case.scope_key, case.saved, &work).unwrap();
    assert!(topics.is_file());
    assert_eq!(fs::read(path).unwrap(), newer);
    assert_eq!(files(&store.directory).len(), 9);
}

#[test]
fn adoption_refuses_corruption_identity_mismatch_and_foreign_writer() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let mut case = adoption();
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path(), &work).unwrap();
    let path = store.path(&case.scope_key, Kind::Summary, &work).unwrap();
    fs::write(&path, b"broken").unwrap();
    assert!(matches!(
        store.adopt(&case.scope_key, case.saved.clone(), &work),
        Err(StorageError::Invalid(_))
    ));
    assert_eq!(fs::read(&path).unwrap(), b"broken");
    fs::remove_file(&path).unwrap();
    store
        .adopt(&case.scope_key, case.saved.clone(), &work)
        .unwrap();
    let mut held = store.read(&path, &work).unwrap().unwrap();
    held.scope_key = "0".repeat(64);
    store.write(&path, held, &work).unwrap();
    assert!(matches!(
        store.adopt(&case.scope_key, case.saved.clone(), &work),
        Err(StorageError::Invalid(_))
    ));
    case.saved.writeup.generated_by.via = Via::Agent;
    assert!(matches!(
        store.adopt(&case.scope_key, case.saved, &work),
        Err(StorageError::Invalid("Only Mashy's text can be moved."))
    ));
}

#[test]
fn forget_visits_all_scopes_and_removes_unreadable_copies_and_temporary_text() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let case = adoption();
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path(), &work).unwrap();
    store
        .adopt(&case.scope_key, case.saved.clone(), &work)
        .unwrap();
    store
        .adopt(&"0".repeat(64), case.saved.clone(), &work)
        .unwrap();
    fs::write(store.directory.join("broken.json"), b"corrupt").unwrap();
    fs::write(store.directory.join(".report-crash"), b"paid private text").unwrap();
    fs::write(store.directory.join(".tmpcrash"), b"paid private text").unwrap();
    let chat = case.saved.chats[0].chat_id.as_str();
    assert_eq!(
        super::super::forget::forget(
            temporary.path(),
            &BTreeSet::from([chat]),
            &BTreeSet::new(),
            &work
        )
        .unwrap(),
        19
    );
    assert!(files(&store.directory).is_empty());
    assert!(!store.directory.join(".report-crash").exists());
    assert!(!store.directory.join(".tmpcrash").exists());
    assert_eq!(
        super::super::forget::forget(
            temporary.path(),
            &BTreeSet::from([chat]),
            &BTreeSet::new(),
            &work
        )
        .unwrap(),
        0
    );
}

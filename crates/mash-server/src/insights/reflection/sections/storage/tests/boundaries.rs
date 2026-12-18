use super::*;
use mash_protocol::insights::document_sections::{Draft, RecordRef, Saved};
use std::{collections::BTreeSet, fs};

fn saved(work: &Work<'_>) -> Saved {
    codec::decode(corpus().cases.remove(0).raw.as_bytes(), work).unwrap()
}

#[test]
fn section_disk_limits_and_invalid_scopes_refuse_before_writing() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path(), &work).unwrap();
    let mut saved = saved(&work);
    for scope in ["../../escape".to_owned(), "A".repeat(64), "0".repeat(63)] {
        assert!(matches!(
            store.path(&scope, saved.content.kind(), &work),
            Err(StorageError::Invalid(_))
        ));
    }
    let path = store
        .path(&saved.scope_key, saved.content.kind(), &work)
        .unwrap();
    saved.content = Draft::Summary {
        headline: "Huge".into(),
        summary: "x".repeat(MAX_BYTES),
    };
    assert!(matches!(
        store.write(&path, saved, &work),
        Err(StorageError::Limit(_))
    ));
    assert!(!path.exists());
    fs::write(&path, vec![b' '; MAX_BYTES + 1]).unwrap();
    assert!(matches!(
        store.read(&path, &work),
        Err(StorageError::Invalid(_))
    ));
}

#[test]
fn unused_section_capacity_is_charged_before_serialization() {
    let cancelled = AtomicBool::new(false);
    let mut work = work(&cancelled);
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path(), &work).unwrap();
    let mut saved = saved(&work);
    saved.chats.reserve_exact(20_000);
    let path = store
        .path(&saved.scope_key, saved.content.kind(), &work)
        .unwrap();
    work.max_bytes = 512 * 1024;
    assert!(matches!(
        store.write(&path, saved, &work),
        Err(StorageError::Work(topics::Error::Budget))
    ));
    assert!(!path.exists());
}

#[test]
fn forgotten_memory_matches_across_sources_and_unrelated_sections_survive() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path(), &work).unwrap();
    let mut saved = saved(&work);
    saved.records = vec![RecordRef {
        source_id: "old-machine".into(),
        record_id: "forgotten-record".into(),
    }];
    let path = store
        .path(&saved.scope_key, saved.content.kind(), &work)
        .unwrap();
    store.write(&path, saved.clone(), &work).unwrap();
    saved.records.clear();
    saved.scope_key = "0".repeat(64);
    let unaffected = store
        .path(&saved.scope_key, saved.content.kind(), &work)
        .unwrap();
    store.write(&unaffected, saved, &work).unwrap();
    let before = fs::read(&unaffected).unwrap();
    assert_eq!(
        super::super::forget::forget(
            temporary.path(),
            &BTreeSet::new(),
            &BTreeSet::from(["forgotten-record"]),
            &work
        )
        .unwrap(),
        1
    );
    assert!(!path.exists());
    assert_eq!(fs::read(unaffected).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn section_symlinks_are_never_read_and_forget_keeps_their_targets() {
    let cancelled = AtomicBool::new(false);
    let work = work(&cancelled);
    let temporary = tempfile::tempdir().unwrap();
    let store = Store::open(temporary.path(), &work).unwrap();
    let saved = saved(&work);
    let target = temporary.path().join("private-target");
    fs::write(&target, b"unrelated target").unwrap();
    let path = store
        .path(&saved.scope_key, saved.content.kind(), &work)
        .unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(matches!(
        store.read(&path, &work),
        Err(StorageError::Invalid(_))
    ));
    assert_eq!(
        super::super::forget::forget(temporary.path(), &BTreeSet::new(), &BTreeSet::new(), &work)
            .unwrap(),
        1
    );
    assert!(!path.exists());
    assert_eq!(fs::read(target).unwrap(), b"unrelated target");
}

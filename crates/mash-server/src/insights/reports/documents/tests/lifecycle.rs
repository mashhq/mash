use super::*;

fn observed<T: std::fmt::Debug>(
    errors: &mut Vec<serde_json::Value>,
    name: &str,
    result: Result<T>,
) {
    let code = match result.unwrap_err() {
        Error::UpgradeRequired => "upgrade_required",
        Error::Store(super::super::super::Error::Conflict) => "report_conflict",
        Error::Store(super::super::super::Error::NotFound) => "report_not_found",
        other => panic!("Unexpected lifecycle error: {other:?}"),
    };
    errors.push(serde_json::json!({"name":name,"code":code}));
}

#[test]
fn genuine_files_remain_unchanged_and_old_reader_cannot_overwrite_new_question_scope() {
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path(), &work).unwrap();
    let reference = reference();
    let original = &reference["lifecycle"]["initial"];
    let id = original["id"].as_str().unwrap();
    let path = store.directory.join(format!("{id}.json"));
    let initial = reference["lifecycle"]["initial_disk"].as_str().unwrap();
    std::fs::write(&path, initial).unwrap();
    let actual = store.get(id, Some(1), &work).unwrap();
    assert_eq!(
        serde_json::to_value(&actual).unwrap(),
        serde_json::to_value(serde_json::from_value::<SavedDocument>(original.clone()).unwrap())
            .unwrap()
    );
    let updated: SavedDocument =
        serde_json::from_value(reference["lifecycle"]["updated"].clone()).unwrap();
    let mut errors = Vec::new();
    observed(
        &mut errors,
        "incoming-upgrade-before-overwrite",
        store.save(&updated.definition, Some(id), Some(1), false, &work),
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), initial);
    let saved = store
        .save(&updated.definition, Some(id), Some(1), true, &work)
        .unwrap();
    assert_eq!(saved.revision, 2);
    let disk = std::fs::read(&path).unwrap();
    let mut disk_value: serde_json::Value = serde_json::from_slice(&disk).unwrap();
    assert!(disk_value["definition"]["scope"].get("topics").is_some());
    let expected_disk: serde_json::Value =
        serde_json::from_str(reference["lifecycle"]["updated_disk"].as_str().unwrap()).unwrap();
    // The clock is the only nondeterministic field when updating the genuine
    // original file; compare every persisted definition/envelope field.
    disk_value["updated_at"] = expected_disk["updated_at"].clone();
    assert_eq!(disk_value, expected_disk);
    observed(
        &mut errors,
        "prior-upgrade-before-removal",
        store.save(&definition(), Some(id), Some(2), false, &work),
    );
    observed(&mut errors, "stale-get", store.get(id, Some(1), &work));
    observed(
        &mut errors,
        "stale-duplicate-before-blank-name",
        store.duplicate(id, 1, " ", &work),
    );
    observed(
        &mut errors,
        "old-reader-get",
        require_question_periods(&store.get(id, None, &work).unwrap().definition, false),
    );
    assert_eq!(std::fs::read(&path).unwrap(), disk);
    let copy = store.duplicate(id, 2, "Copy", &work).unwrap();
    assert_eq!(copy.revision, 1);
    assert_ne!(copy.id, id);
    store.delete(&copy.id, 1, &work).unwrap();
    observed(&mut errors, "deleted-get", store.get(&copy.id, None, &work));
    assert_eq!(
        serde_json::to_value(errors).unwrap(),
        reference["lifecycle"]["errors"]
    );
    assert_eq!(store.list(&work).unwrap().len(), 1);
}

#[test]
fn concurrent_document_revisions_have_one_winner_and_no_partial_files() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    let first = store.save(&definition(), None, None, true, &work).unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let mut threads = Vec::new();
    for _ in 0..2 {
        let path = temp.path().to_path_buf();
        let id = first.id.clone();
        let barrier = barrier.clone();
        threads.push(std::thread::spawn(move || {
            let signal = AtomicBool::new(false);
            let work = super::work(&signal);
            let store = Store::open(&path, &work).unwrap();
            barrier.wait();
            store
                .save(&definition(), Some(&id), Some(1), true, &work)
                .is_ok()
        }));
    }
    assert_eq!(
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .filter(|won| *won)
            .count(),
        1
    );
    assert_eq!(store.get(&first.id, None, &work).unwrap().revision, 2);
    assert!(std::fs::read_dir(&store.directory).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".tmp")
    }));
}

use super::*;

#[test]
fn report_ids_formats_identity_and_hard_byte_limits_fail_without_rewriting() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    for id in ["../outside", "", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "abcd"] {
        assert_eq!(code(store.get(id, &work).unwrap_err()), "invalid_report_id");
    }
    let first = store.save(&definition("A"), None, None, &work).unwrap();
    let path = temp.path().join(format!("{}.json", first.id));
    let original = std::fs::read(&path).unwrap();
    let mut invalid: serde_json::Value = serde_json::from_slice(&original).unwrap();
    invalid["format_version"] = 1.into();
    let raw = serde_json::to_vec(&invalid).unwrap();
    std::fs::write(&path, &raw).unwrap();
    assert_eq!(
        code(store.get(&first.id, &work).unwrap_err()),
        "invalid_report"
    );
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    invalid["format_version"] = 2.into();
    invalid["id"] = "0".repeat(32).into();
    std::fs::write(&path, serde_json::to_vec(&invalid).unwrap()).unwrap();
    assert_eq!(
        code(store.get(&first.id, &work).unwrap_err()),
        "invalid_report"
    );
    let oversized = std::fs::File::create(&path).unwrap();
    oversized.set_len((MAX_BYTES + 1) as u64).unwrap();
    assert_eq!(
        code(store.get(&first.id, &work).unwrap_err()),
        "invalid_report"
    );
    assert_eq!(
        std::fs::metadata(path).unwrap().len(),
        (MAX_BYTES + 1) as u64
    );
    assert_eq!(
        code(
            store
                .save(&definition("A"), Some(&first.id), None, &work)
                .unwrap_err()
        ),
        "report_revision"
    );
}

#[test]
fn report_quotas_count_matching_names_before_loading_any_definition() {
    let temp = tempfile::tempdir().unwrap();
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(temp.path(), &work).unwrap();
    for index in 0..MAX_REPORTS {
        std::fs::write(
            temp.path().join(format!("{index:032x}.json")),
            b"unsupported",
        )
        .unwrap();
    }
    assert_eq!(
        code(store.save(&definition("A"), None, None, &work).unwrap_err()),
        "report_limit"
    );
    std::fs::write(temp.path().join("one-more.json"), b"unsupported").unwrap();
    assert_eq!(code(store.list(&work).unwrap_err()), "report_limit");
    assert_eq!(
        std::fs::read(temp.path().join("00000000000000000000000000000000.json")).unwrap(),
        b"unsupported"
    );
}

#[cfg(unix)]
#[test]
fn report_symlinks_are_refused_and_shared_lock_inode_and_private_modes_survive_edits() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    let temp = tempfile::tempdir().unwrap();
    let directory = temp.path().join("reports");
    let signal = AtomicBool::new(false);
    let work = work(&signal);
    let store = Store::open(&directory, &work).unwrap();
    let first = store.save(&definition("A"), None, None, &work).unwrap();
    let lock = directory.join(".lock");
    let inode = std::fs::metadata(&lock).unwrap().ino();
    let path = directory.join(format!("{}.json", first.id));
    assert_eq!(
        std::fs::metadata(&directory).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    store
        .save(&definition("B"), Some(&first.id), Some(1), &work)
        .unwrap();
    assert_eq!(std::fs::metadata(&lock).unwrap().ino(), inode);
    let raw = std::fs::read(&path).unwrap();
    let target = temp.path().join("outside");
    std::fs::rename(&path, &target).unwrap();
    symlink(&target, &path).unwrap();
    assert_eq!(
        code(store.get(&first.id, &work).unwrap_err()),
        "invalid_report"
    );
    assert_eq!(std::fs::read(target).unwrap(), raw);
    let root_link = temp.path().join("linked-reports");
    symlink(&directory, &root_link).unwrap();
    assert!(matches!(
        Store::open(&root_link, &work),
        Err(Error::InvalidReport(_))
    ));
}

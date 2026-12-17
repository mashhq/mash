use super::*;

#[test]
fn copy_is_verified_without_following_links_and_keeps_executables() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::create_dir(source.join("native")).unwrap();
    fs::write(source.join("native/owner.lock"), b"not copied").unwrap();
    fs::write(source.join("program"), b"made up program").unwrap();
    fs::set_permissions(source.join("program"), fs::Permissions::from_mode(0o755)).unwrap();
    symlink("missing-external-target", source.join("link")).unwrap();
    let target = directory.path().join("copy");
    let skip = [Path::new("native/owner.lock")];
    let original = inspect(&source, &skip).unwrap();
    assert_eq!(measure(&source, &skip).unwrap(), original.bytes);
    assert_eq!(copy(&source, &target, &skip).unwrap(), original);
    assert_eq!(inspect(&target, &skip).unwrap(), original);
    assert!(!target.join("native/owner.lock").exists());
    assert_eq!(
        fs::read_link(target.join("link")).unwrap(),
        Path::new("missing-external-target")
    );
    assert_eq!(
        fs::metadata(target.join("program"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    fs::write(target.join("program"), b"altered program").unwrap();
    assert_ne!(inspect(&target, &skip).unwrap().digest, original.digest);
    assert!(copy(&source, &target, &skip).is_err());
    assert!(copy(&source, &source.join("recursive"), &skip).is_err());
}

#[test]
fn special_files_and_permission_changes_are_detected() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("file"), b"same bytes").unwrap();
    let original = inspect(&source, &[]).unwrap();
    fs::set_permissions(source.join("file"), fs::Permissions::from_mode(0o700)).unwrap();
    assert_ne!(inspect(&source, &[]).unwrap().digest, original.digest);
    let _socket = std::os::unix::net::UnixListener::bind(source.join("socket")).unwrap();
    assert!(measure(&source, &[]).is_err());
}

#[test]
fn restore_replaces_all_state_but_preserves_locked_inodes_and_blocker() {
    use std::os::unix::fs::MetadataExt as _;
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("backup");
    let target = directory.path().join("service");
    fs::create_dir(&source).unwrap();
    fs::create_dir(source.join("native")).unwrap();
    for name in ["postgres", "qdrant", "settings", "program"] {
        fs::write(source.join(name), format!("old {name}")).unwrap();
    }
    fs::set_permissions(source.join("program"), fs::Permissions::from_mode(0o755)).unwrap();
    copy(&source, &target, &[]).unwrap();
    let keep = [
        Path::new("native/owner.lock"),
        Path::new("native/restore.json"),
    ];
    fs::write(target.join(keep[0]), b"lock").unwrap();
    fs::write(target.join(keep[1]), b"restore in progress").unwrap();
    let inode = fs::metadata(target.join(keep[0])).unwrap().ino();
    let lock = crate::file_lock::FileLock::try_exclusive(
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(target.join(keep[0]))
            .unwrap(),
    )
    .unwrap()
    .unwrap();
    let outside = directory.path().join("outside");
    fs::write(&outside, b"leave alone").unwrap();
    symlink(&outside, target.join("candidate-link")).unwrap();
    fs::create_dir(target.join("candidate-data")).unwrap();
    fs::write(target.join("candidate-data/new"), b"new schema data").unwrap();
    fs::write(target.join("postgres"), b"migrated database").unwrap();
    let expected = inspect(&source, &keep).unwrap();
    assert_eq!(
        restore(&source, &target, &keep, &expected).unwrap(),
        expected
    );
    assert_eq!(inspect(&source, &keep).unwrap(), expected);
    assert_eq!(fs::metadata(target.join(keep[0])).unwrap().ino(), inode);
    assert_eq!(
        fs::read(target.join(keep[1])).unwrap(),
        b"restore in progress"
    );
    assert!(!target.join("candidate-data").exists());
    assert!(!target.join("candidate-link").exists());
    assert_eq!(fs::read(outside).unwrap(), b"leave alone");
    assert!(
        crate::file_lock::FileLock::try_exclusive(
            fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(target.join(keep[0]))
                .unwrap(),
        )
        .unwrap()
        .is_none()
    );
    drop(lock);
}

#[test]
fn restore_refuses_unverified_source_and_unsafe_preservation_before_deletion() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("backup");
    let target = directory.path().join("service");
    fs::create_dir(&source).unwrap();
    fs::create_dir(source.join("native")).unwrap();
    fs::write(source.join("data"), b"backup").unwrap();
    copy(&source, &target, &[]).unwrap();
    let expected = inspect(&source, &[]).unwrap();
    fs::write(source.join("data"), b"tampered").unwrap();
    assert!(restore(&source, &target, &[], &expected).is_err());
    assert_eq!(fs::read(target.join("data")).unwrap(), b"backup");
    fs::write(source.join("data"), b"backup").unwrap();
    assert!(restore(&source, &source, &[], &expected).is_err());
    assert!(restore(&source, &target, &[Path::new("../escape")], &expected).is_err());
    let outside = directory.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("owner.lock"), b"outside lock").unwrap();
    fs::remove_dir(target.join("native")).unwrap();
    symlink(&outside, target.join("native")).unwrap();
    assert!(
        restore(
            &source,
            &target,
            &[Path::new("native/owner.lock")],
            &expected
        )
        .is_err()
    );
    assert_eq!(fs::read(target.join("data")).unwrap(), b"backup");
    assert_eq!(
        fs::read(outside.join("owner.lock")).unwrap(),
        b"outside lock"
    );
}

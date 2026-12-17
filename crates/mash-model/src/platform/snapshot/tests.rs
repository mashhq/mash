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

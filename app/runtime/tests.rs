use super::*;

#[test]
fn runtime_inventory_is_scoped_by_configuration_path() {
    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("mash");
    std::fs::write(&executable, "fixture").unwrap();
    let paths = Paths {
        config: Some(root.path().join("node.toml")),
        ..Paths::default()
    };
    let _lease = Lease::fixture(&paths, &executable);
    let inventory = inspect(&paths);
    assert!(inventory.complete);
    assert_eq!(inventory.processes.len(), 1);
    let other = Paths {
        config: Some(root.path().join("other.toml")),
        ..Paths::default()
    };
    assert!(inspect(&other).processes.is_empty());
    let encoded = serde_json::to_value(inventory).unwrap();
    assert!(encoded["processes"][0].get("schema_version").is_none());
}

#[cfg(unix)]
#[test]
fn runtime_inventory_is_unverified_when_its_relative_configuration_cannot_be_resolved() {
    const CHILD: &str = "MASH_TEST_RUNTIME_DELETED_CWD";
    if std::env::var_os(CHILD).is_some() {
        let root = tempfile::tempdir().unwrap();
        let cwd = root.path().join("removed");
        std::fs::create_dir(&cwd).unwrap();
        std::env::set_current_dir(&cwd).unwrap();
        std::fs::remove_dir(cwd).unwrap();
        let report = inspect(&Paths {
            config: Some("relative.toml".into()),
            ..Paths::default()
        });
        std::env::set_current_dir(root.path()).unwrap();
        assert!(!report.complete);
        assert!(report.processes.is_empty());
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "runtime::tests::runtime_inventory_is_unverified_when_its_relative_configuration_cannot_be_resolved", "--nocapture"])
        .env(CHILD, "1")
        .output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn runtime_admission_and_inventory_follow_executable_replacement() {
    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("mash");
    std::fs::write(&executable, "old").unwrap();
    let paths = Paths {
        config: Some(root.path().join("node.toml")),
        ..Paths::default()
    };
    let lease = Lease::fixture(&paths, &executable);
    lease.ensure_current().unwrap();
    let report = inspect(&paths);
    assert!(report.complete);
    assert_eq!(report.processes.len(), 1);
    assert_eq!(report.processes[0].state, State::Current);
    let replacement = root.path().join("replacement");
    // A different size: Windows identity is size and modification time, and
    // writes milliseconds apart can share a timestamp tick.
    std::fs::write(&replacement, "new release").unwrap();
    std::fs::rename(replacement, &executable).unwrap();
    assert!(lease.ensure_current().is_err());
    assert_eq!(inspect(&paths).processes[0].state, State::Superseded);
    std::fs::remove_file(&executable).unwrap();
    assert!(lease.ensure_current().is_err());
    assert_eq!(inspect(&paths).processes[0].state, State::Unverified);
    drop(lease);
    assert!(inspect(&paths).processes.is_empty());
}

#[cfg(unix)]
#[test]
fn runtime_checks_invocation_symlink_and_in_place_changes() {
    let root = tempfile::tempdir().unwrap();
    let old = root.path().join("old");
    let new = root.path().join("new");
    let executable = root.path().join("mash");
    std::fs::write(&old, "original").unwrap();
    std::fs::write(&new, "replacement").unwrap();
    std::os::unix::fs::symlink(&old, &executable).unwrap();
    let paths = Paths {
        config: Some(root.path().join("node.toml")),
        ..Paths::default()
    };
    let lease = Lease::fixture(&paths, &executable);
    lease.ensure_current().unwrap();
    let link = root.path().join("next-link");
    std::os::unix::fs::symlink(&new, &link).unwrap();
    std::fs::rename(link, &executable).unwrap();
    assert!(lease.ensure_current().is_err());
    let lease = Lease::fixture(&paths, &old);
    std::fs::write(&old, "changed in place").unwrap();
    assert!(lease.ensure_current().is_err());
}

#[test]
fn runtime_inventory_ignores_abandoned_records_and_reports_unverifiable_evidence() {
    let root = tempfile::tempdir().unwrap();
    let paths = Paths {
        config: Some(root.path().join("absent/node.toml")),
        ..Paths::default()
    };
    assert!(inspect(&paths).complete);
    assert!(!root.path().join("absent").exists());
    let directory = root.path().join("records");
    std::fs::create_dir(&directory).unwrap();
    let malformed = directory.join("malformed");
    std::fs::write(&malformed, "not-json").unwrap();
    assert!(!inspect_directory(&directory).complete);
    let locked = File::create(malformed.with_extension("lock")).unwrap();
    assert!(inspect_directory(&directory).complete);
    locked.try_lock().unwrap();
    assert!(!inspect_directory(&directory).complete);
    drop(locked);
    std::fs::write(&malformed, vec![b' '; 16_385]).unwrap();
    assert!(!inspect_directory(&directory).complete);
}

#[test]
fn runtime_registration_does_not_recapture_a_replaced_identity() {
    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("mash");
    std::fs::write(&executable, "running").unwrap();
    let running = identity(&executable).unwrap();
    std::fs::write(&executable, "new release").unwrap();
    let lease = Lease::create(root.path(), executable, running, Kind::Mcp).unwrap();
    assert!(lease.ensure_current().is_err());
}

#[test]
fn runtime_inventory_distinguishes_a_different_unchanged_build_from_replacement() {
    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("old-release");
    std::fs::write(&executable, "running").unwrap();
    let paths = Paths {
        config: Some(root.path().join("node.toml")),
        ..Paths::default()
    };
    let mut lease = Lease::fixture(&paths, &executable);
    lease.record.build_revision = "another-build".into();
    let record_path = std::fs::read_dir(directory(&paths).unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .unwrap();
    std::fs::write(record_path, serde_json::to_vec(&lease.record).unwrap()).unwrap();
    assert_eq!(inspect(&paths).processes[0].state, State::DifferentBuild);
    lease.ensure_current().unwrap();
}

#[cfg(unix)]
#[test]
fn a_restart_waits_for_the_replacement_to_settle() {
    let root = tempfile::tempdir().unwrap();
    let executable = root.path().join("mash");
    let short = std::time::Duration::from_millis(20);
    assert!(
        !settled(&executable, short, short),
        "a missing replacement is never started"
    );
    std::fs::write(&executable, "replacement").unwrap();
    assert!(settled(&executable, short, short));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writer = {
        let (executable, stop) = (executable.clone(), stop.clone());
        std::thread::spawn(move || {
            let mut length = 2;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                std::fs::write(&executable, "x".repeat(length)).unwrap();
                length += 1;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        })
    };
    assert!(
        !settled(&executable, short, std::time::Duration::ZERO),
        "a replacement still being written is not started"
    );
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    writer.join().unwrap();
    assert!(settled(
        &executable,
        short,
        std::time::Duration::from_secs(5)
    ));
}

#[test]
fn started_executable_sees_its_file_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("mash");
    std::fs::write(&path, "old").unwrap();
    let started = StartedExecutable(Some((path.clone(), identity(&path).unwrap())));
    assert!(!started.replaced());
    let incoming = directory.path().join("mash.incoming");
    std::fs::write(&incoming, "new release").unwrap();
    std::fs::rename(&incoming, &path).unwrap();
    assert!(started.replaced());
    std::fs::remove_file(&path).unwrap();
    assert!(started.replaced());
    assert!(!StartedExecutable(None).replaced());
}

#[test]
fn a_program_started_by_bare_name_is_found_as_the_lookup_found_it() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("bin");
    let name = if cfg!(windows) { "mash.exe" } else { "mash" };
    let program = folder.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(&program, "fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = std::env::join_paths([root.path().join("empty"), folder.clone()]).unwrap();
    // As an agent starts `mash mcp` with no shell: only the bare name.
    assert_eq!(
        invoked(Path::new("mash"), &path, root.path()),
        Some(program.clone())
    );
    assert_eq!(
        invoked(Path::new(name), &path, root.path()),
        Some(program.clone())
    );
    assert_eq!(invoked(Path::new("other"), &path, root.path()), None);
    // A path is taken as it is, a relative one from the working directory.
    assert_eq!(invoked(&program, &path, root.path()), Some(program.clone()));
    assert_eq!(
        invoked(&Path::new("bin").join(name), &path, root.path()),
        Some(program)
    );
}

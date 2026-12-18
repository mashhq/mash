//! Execute ignored cases only inside an isolated root container with disk TMPDIR.
use super::*;
use std::os::unix::{
    fs::{MetadataExt, PermissionsExt, symlink},
    process::CommandExt,
};

fn fixture() -> tempfile::TempDir {
    assert!(
        rustix::process::geteuid().is_root(),
        "requires isolated root container"
    );
    let root = tempfile::tempdir().unwrap();
    let group = root.path().join("group/reflections");
    std::fs::create_dir_all(&group).unwrap();
    std::fs::write(
        group.join("paid\n雪.scores.json"),
        b"paid bytes must survive\x00\xff",
    )
    .unwrap();
    std::fs::write(group.join(".lock"), b"").unwrap();
    for path in [
        root.path().to_path_buf(),
        root.path().join("group"),
        group.clone(),
    ] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        fs::fchown(
            File::open(path).unwrap(),
            Some(Uid::from_raw(LEGACY)),
            Some(Gid::from_raw(LEGACY)),
        )
        .unwrap();
    }
    for path in [group.join("paid\n雪.scores.json"), group.join(".lock")] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        fs::fchown(
            File::open(path).unwrap(),
            Some(Uid::from_raw(LEGACY)),
            Some(Gid::from_raw(LEGACY)),
        )
        .unwrap();
    }
    root
}
fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(30)
}
fn migrate(root: &std::path::Path) -> io::Result<Receipt> {
    handoff(File::open(root)?, deadline(), |_| Ok(()))
}
fn paid(root: &std::path::Path) -> std::path::PathBuf {
    root.join("group/reflections/paid\n雪.scores.json")
}

#[test]
#[ignore = "isolated synthetic Linux volume, UID 0 only; never run on host"]
fn actual_private_paid_bytes_modes_lock_and_writer_access_survive() {
    let root = fixture();
    let contents = std::fs::read(paid(root.path())).unwrap();
    let lock = root.path().join("group/reflections/.lock");
    let inode = lock.metadata().unwrap().ino();
    let result = migrate(root.path()).unwrap();
    assert_eq!(result.entries, 5);
    assert_eq!(result.changed, 5);
    assert_eq!(lock.metadata().unwrap().ino(), inode);
    assert_eq!(std::fs::read(paid(root.path())).unwrap(), contents);
    for path in [
        root.path().to_path_buf(),
        root.path().join("group/reflections"),
    ] {
        let metadata = path.metadata().unwrap();
        assert_eq!(
            (metadata.uid(), metadata.gid(), metadata.mode() & 0o7777),
            (CURRENT, CURRENT, 0o700)
        );
    }
    for path in [paid(root.path()), lock, root.path().join(RECEIPT)] {
        let metadata = path.metadata().unwrap();
        assert_eq!(
            (metadata.uid(), metadata.gid(), metadata.mode() & 0o7777),
            (CURRENT, CURRENT, 0o600)
        );
    }
    // Both future containers use this same UID. The old writer cannot keep
    // reading private paid data after the explicit stopped-writer handoff.
    for (uid, expected) in [(CURRENT, true), (LEGACY, false)] {
        let status = std::process::Command::new("/bin/sh")
            .args(["-c", "cat \"$1\" >/dev/null", "writer"])
            .arg(paid(root.path()))
            .uid(uid)
            .gid(uid)
            .status()
            .unwrap();
        assert_eq!(status.success(), expected);
    }
    let again = migrate(root.path()).unwrap();
    assert_eq!(again.changed, 0);
    assert_eq!(std::fs::read(paid(root.path())).unwrap(), contents);
}

#[test]
#[ignore = "isolated synthetic Linux volume, UID 0 only; never run on host"]
fn complete_rejected_preflight_never_changes_existing_ownership() {
    for invalid in ["symlink", "hardlink", "owner", "setid", "fifo"] {
        let root = fixture();
        let bad = root.path().join("bad");
        match invalid {
            "symlink" => symlink(paid(root.path()), &bad).unwrap(),
            "hardlink" => std::fs::hard_link(paid(root.path()), &bad).unwrap(),
            "fifo" => fs::mknodat(
                File::open(root.path()).unwrap(),
                "bad",
                fs::FileType::Fifo,
                Mode::RUSR,
                0,
            )
            .unwrap(),
            _ => {
                std::fs::write(&bad, b"refuse").unwrap();
                let file = File::open(&bad).unwrap();
                fs::fchown(
                    &file,
                    Some(Uid::from_raw(if invalid == "owner" {
                        10003
                    } else {
                        LEGACY
                    })),
                    Some(Gid::from_raw(LEGACY)),
                )
                .unwrap();
                if invalid == "setid" {
                    assert!(
                        std::process::Command::new("/bin/chmod")
                            .args(["4600"])
                            .arg(&bad)
                            .uid(LEGACY)
                            .gid(LEGACY)
                            .status()
                            .unwrap()
                            .success()
                    );
                }
            }
        }
        assert!(migrate(root.path()).is_err(), "accepted {invalid}");
        assert_eq!(root.path().metadata().unwrap().uid(), LEGACY);
        assert_eq!(paid(root.path()).metadata().unwrap().uid(), LEGACY);
        assert!(!root.path().join(RECEIPT).exists());
    }
}

#[test]
#[ignore = "isolated synthetic Linux volume, UID 0 only; never run on host"]
fn interrupted_handoff_resumes_without_rewriting_paid_data() {
    if let Some(root) = std::env::var_os("MASH_TEST_OWNERSHIP_CHILD_ROOT") {
        let marker = std::env::var_os("MASH_TEST_OWNERSHIP_CHILD_MARKER").unwrap();
        let mut calls = 0;
        handoff(File::open(root).unwrap(), deadline(), |_| {
            calls += 1;
            if calls == 2 {
                let mut file = File::create(&marker)?;
                file.write_all(b"first ownership change is synced")?;
                file.sync_all()?;
                loop {
                    std::thread::park();
                }
            }
            Ok(())
        })
        .unwrap();
        panic!("interruption child unexpectedly completed");
    }
    let root = fixture();
    let contents = std::fs::read(paid(root.path())).unwrap();
    let marker = root.path().with_extension("ready");
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "platform::insights_ownership::linux::tests::interrupted_handoff_resumes_without_rewriting_paid_data", "--ignored", "--nocapture"])
        .env("MASH_TEST_OWNERSHIP_CHILD_ROOT", root.path())
        .env("MASH_TEST_OWNERSHIP_CHILD_MARKER", &marker)
        .spawn().unwrap();
    let limit = Instant::now() + Duration::from_secs(10);
    while !marker.exists() && Instant::now() < limit {
        assert!(
            child.try_wait().unwrap().is_none(),
            "child exited before durable change"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let acknowledged = marker.exists();
    child.kill().unwrap();
    assert!(!child.wait().unwrap().success());
    assert!(acknowledged, "no acknowledged durable ownership change");
    std::fs::remove_file(marker).unwrap();
    assert!(!root.path().join(RECEIPT).exists());
    let result = migrate(root.path()).unwrap();
    assert_eq!(result.changed, 4);
    assert_eq!(std::fs::read(paid(root.path())).unwrap(), contents);
    assert!(handoff(File::open(root.path()).unwrap(), Instant::now(), |_| Ok(())).is_err());
    let guard = FileLock::try_exclusive(File::open(root.path()).unwrap())
        .unwrap()
        .unwrap();
    assert!(migrate(root.path()).is_err());
    drop(guard);
}

#[test]
#[ignore = "isolated synthetic Linux volume, UID 0 only; never run on host"]
fn pathname_replacement_cannot_redirect_descriptor_ownership() {
    let root = fixture();
    let outside = tempfile::NamedTempFile::new().unwrap();
    let mut replaced = false;
    let result = handoff(File::open(root.path()).unwrap(), deadline(), |_| {
        if !replaced {
            let path = paid(root.path());
            std::fs::rename(&path, path.with_extension("kept")).unwrap();
            symlink(outside.path(), &path).unwrap();
            replaced = true;
        }
        Ok(())
    });
    assert!(result.is_err());
    assert_eq!(outside.as_file().metadata().unwrap().uid(), 0);
    assert!(!root.path().join(RECEIPT).exists());
}

#[test]
#[ignore = "isolated synthetic Linux volume, UID 0 only; never run on host"]
fn entry_and_depth_limits_refuse_before_any_ownership_change() {
    let root = fixture();
    let directory = File::open(root.path()).unwrap();
    for index in 0..LIMIT {
        let file = fs::openat(
            &directory,
            format!("entry-{index}"),
            OFlags::CREATE | OFlags::WRONLY | OFlags::EXCL,
            Mode::RUSR | Mode::WUSR,
        )
        .unwrap();
        fs::fchown(
            file,
            Some(Uid::from_raw(LEGACY)),
            Some(Gid::from_raw(LEGACY)),
        )
        .unwrap();
    }
    assert!(migrate(root.path()).is_err());
    assert_eq!(paid(root.path()).metadata().unwrap().uid(), LEGACY);
    assert_eq!(root.path().metadata().unwrap().uid(), LEGACY);
    let root = fixture();
    let mut path = root.path().to_path_buf();
    for _ in 0..=DEPTH {
        path.push("deep");
        std::fs::create_dir(&path).unwrap();
        fs::fchown(
            File::open(&path).unwrap(),
            Some(Uid::from_raw(LEGACY)),
            Some(Gid::from_raw(LEGACY)),
        )
        .unwrap();
    }
    assert!(migrate(root.path()).is_err());
    assert_eq!(root.path().metadata().unwrap().uid(), LEGACY);
}

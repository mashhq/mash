use super::*;
use crate::native::{
    children,
    layout::Layout,
    state::{Child, Phase as ChildPhase, State},
    tests::SETTINGS_TEXT,
};

pub(in crate::native::deployment) fn fixture() -> (tempfile::TempDir, PathBuf, Layout) {
    let directory = tempfile::tempdir().unwrap();
    let service = directory.path().join("service");
    let layout = Layout::new(&service);
    layout.create().unwrap();
    std::fs::write(service.join(crate::SETTINGS), SETTINGS_TEXT).unwrap();
    std::fs::write(layout.lock(), b"").unwrap();
    let mut state = State::new(
        "test",
        children::ports(SETTINGS_TEXT).unwrap(),
        &Child::ORDER,
    );
    let mut process = std::process::Command::new("true").spawn().unwrap();
    state.pid = process.id();
    process.wait().unwrap();
    for child in &mut state.children {
        child.phase = ChildPhase::Stopped;
    }
    state.write(&layout).unwrap();
    for name in ["postgres", "qdrant", "server", "insights"] {
        platform::durable::directory(&layout.data().join(name)).unwrap();
        std::fs::write(
            layout.data().join(name).join("fixture"),
            format!("made up {name}"),
        )
        .unwrap();
    }
    std::fs::write(layout.programs().join("program"), b"made up executable").unwrap();
    let release = directory.path().join("release");
    std::fs::create_dir(&release).unwrap();
    for name in ["mash", "mash-server"] {
        use std::os::unix::fs::PermissionsExt as _;
        let path = release.join(name);
        std::fs::write(&path, format!("old {name}")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let bin = directory.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::os::unix::fs::symlink(release.join("mash"), bin.join("mash")).unwrap();
    (directory, service, layout)
}

#[test]
fn cold_backup_preserves_complete_service_and_excludes_live_lock_inodes() {
    let (directory, service, _) = fixture();
    let job = directory.path().join("backup");
    let report = backup(
        &service,
        &job,
        &service.parent().unwrap().join("bin/mash"),
        &"a".repeat(40),
        &"b".repeat(40),
        &"c".repeat(32),
    )
    .unwrap();
    assert!(matches!(report.phase, Phase::Ready));
    assert!(report.bytes > 0);
    assert_eq!(
        report.digest.as_deref(),
        Some(
            platform::snapshot::inspect(&job.join("service"), &SKIP.map(Path::new))
                .unwrap()
                .digest
                .as_str()
        )
    );
    for name in ["postgres", "qdrant", "server", "insights"] {
        assert_eq!(
            std::fs::read(job.join("service/native/data").join(name).join("fixture")).unwrap(),
            format!("made up {name}").as_bytes()
        );
    }
    assert_eq!(
        std::fs::read(job.join("service").join(crate::SETTINGS)).unwrap(),
        SETTINGS_TEXT.as_bytes()
    );
    assert!(job.join("service/native/programs/program").is_file());
    for name in SKIP {
        assert!(!job.join("service").join(name).exists());
        assert!(service.join(name).is_file());
    }
    assert!(
        backup(
            &service,
            &job,
            &service.parent().unwrap().join("bin/mash"),
            &"a".repeat(40),
            &"b".repeat(40),
            &"c".repeat(32)
        )
        .is_err()
    );
}

#[test]
fn backup_preserves_a_release_carrying_its_connector_readers() {
    use std::os::unix::fs::PermissionsExt as _;
    let (directory, service, _) = fixture();
    let readers = directory.path().join("release/connectors/agent-readers");
    std::fs::create_dir_all(&readers).unwrap();
    let connector = readers.join("mash-agent-connector-py");
    std::fs::write(&connector, b"old connector reader").unwrap();
    std::fs::set_permissions(connector, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(readers.join("connectors.toml"), b"old manifest").unwrap();
    let job = directory.path().join("backup");
    let report = backup(
        &service,
        &job,
        &service.parent().unwrap().join("bin/mash"),
        &"a".repeat(40),
        &"b".repeat(40),
        &"c".repeat(32),
    )
    .unwrap();
    assert!(matches!(report.phase, Phase::Ready));
    assert_eq!(
        std::fs::read(job.join("release/connectors/agent-readers/mash-agent-connector-py"))
            .unwrap(),
        b"old connector reader"
    );
    assert_eq!(
        std::fs::read(job.join("release/connectors/agent-readers/connectors.toml")).unwrap(),
        b"old manifest"
    );
}

#[test]
fn backup_rejects_a_release_with_a_stray_entry() {
    let (directory, service, _) = fixture();
    std::fs::write(directory.path().join("release/stray"), b"not the release").unwrap();
    let job = directory.path().join("backup");
    assert!(
        backup(
            &service,
            &job,
            &service.parent().unwrap().join("bin/mash"),
            &"a".repeat(40),
            &"b".repeat(40),
            &"c".repeat(32),
        )
        .is_err()
    );
}

#[test]
fn running_or_pending_services_and_external_storage_are_not_backed_up() {
    let (directory, service, layout) = fixture();
    let job = directory.path().join("backup");
    let held = crate::native::owner::claim(&layout).unwrap();
    assert!(
        backup(
            &service,
            &job,
            &service.parent().unwrap().join("bin/mash"),
            &"a".repeat(40),
            &"b".repeat(40),
            &"c".repeat(32)
        )
        .is_err()
    );
    drop(held);
    let gate = DeploymentGate {
        revision: "a".repeat(40),
        operation: "d".repeat(32),
        probe_token: "e".repeat(64),
        phase: DeploymentPhase::Pending,
    };
    platform::durable::replace(
        &layout.root.join("deployment/gate.json"),
        &serde_json::to_vec(&gate).unwrap(),
    )
    .unwrap();
    assert!(
        backup(
            &service,
            &job,
            &service.parent().unwrap().join("bin/mash"),
            &"a".repeat(40),
            &"b".repeat(40),
            &"c".repeat(32)
        )
        .is_err()
    );
    platform::durable::remove_directory(&layout.root.join("deployment")).unwrap();
    std::fs::write(directory.path().join("outside"), b"not part of the service").unwrap();
    std::os::unix::fs::symlink(
        directory.path().join("outside"),
        layout.data().join("external"),
    )
    .unwrap();
    assert!(
        backup(
            &service,
            &job,
            &service.parent().unwrap().join("bin/mash"),
            &"a".repeat(40),
            &"b".repeat(40),
            &"c".repeat(32)
        )
        .is_err()
    );
    assert!(!job.exists());
}

#[test]
fn backup_refuses_a_job_inside_the_service() {
    let (_directory, service, _) = fixture();
    assert!(
        backup(
            &service,
            &service.join("backup"),
            &service.parent().unwrap().join("bin/mash"),
            &"a".repeat(40),
            &"b".repeat(40),
            &"c".repeat(32)
        )
        .is_err()
    );
    assert!(!service.join("backup").exists());
}

use super::*;
use crate::native::layout::Layout;

fn prepared() -> (tempfile::TempDir, PathBuf, PathBuf, Layout) {
    let (directory, service, layout) = backup::tests::fixture();
    let job = directory.path().join("backup");
    assert_eq!(
        backup::entry(&[
            service.clone().into(),
            job.clone().into(),
            "a".repeat(40).into(),
            "b".repeat(40).into(),
            "c".repeat(32).into(),
        ]),
        0
    );
    gate(&layout, DeploymentPhase::Pending);
    (directory, service, job, layout)
}

fn gate(layout: &Layout, phase: DeploymentPhase) {
    let gate = DeploymentGate {
        revision: "b".repeat(40),
        operation: "c".repeat(32),
        probe_token: "d".repeat(64),
        phase,
    };
    platform::durable::replace(
        &layout.root.join("deployment/gate.json"),
        &serde_json::to_vec(&gate).unwrap(),
    )
    .unwrap();
}

fn run(service: &Path, job: &Path) -> Result<Receipt, AppError> {
    restore(
        service,
        job,
        &"a".repeat(40),
        &"b".repeat(40),
        &"c".repeat(32),
    )
}

#[test]
fn pending_candidate_restores_every_store_and_stays_blocked() {
    let (_directory, service, job, layout) = prepared();
    for name in ["postgres", "qdrant", "server", "insights"] {
        std::fs::write(
            layout.data().join(name).join("fixture"),
            b"candidate schema",
        )
        .unwrap();
    }
    let receipt = run(&service, &job).unwrap();
    assert!(matches!(receipt.phase, Phase::Restored));
    for name in ["postgres", "qdrant", "server", "insights"] {
        assert_eq!(
            std::fs::read(layout.data().join(name).join("fixture")).unwrap(),
            format!("made up {name}").as_bytes()
        );
    }
    assert!(crate::native::start_lock(&layout).is_err());
    assert!(crate::native::owner::claim(&layout).is_err());
    assert!(run(&service, &job).is_err());
    assert!(
        backup::verified(
            &job,
            &service,
            &"a".repeat(40),
            &"b".repeat(40),
            &"c".repeat(32)
        )
        .is_ok()
    );
}

#[test]
fn active_unknown_mismatched_and_altered_backups_never_restore() {
    let (_directory, service, job, layout) = prepared();
    let fixture = layout.data().join("postgres/fixture");
    std::fs::write(&fixture, b"candidate").unwrap();
    gate(&layout, DeploymentPhase::Active);
    assert!(run(&service, &job).is_err());
    std::fs::write(layout.root.join("deployment/gate.json"), b"invalid").unwrap();
    assert!(run(&service, &job).is_err());
    gate(&layout, DeploymentPhase::Pending);
    assert!(
        restore(
            &service,
            &job,
            &"a".repeat(40),
            &"b".repeat(40),
            &"e".repeat(32)
        )
        .is_err()
    );
    assert!(
        restore(
            &service,
            &job,
            &"e".repeat(40),
            &"b".repeat(40),
            &"c".repeat(32)
        )
        .is_err()
    );
    std::fs::write(
        job.join("service/native/data/postgres/fixture"),
        b"corrupt backup",
    )
    .unwrap();
    assert!(run(&service, &job).is_err());
    assert_eq!(std::fs::read(fixture).unwrap(), b"candidate");
    assert!(unblocked(&layout).is_ok());
}

#[test]
fn live_owner_and_existing_blockers_refuse_restore() {
    let (_directory, service, job, layout) = prepared();
    let lock = crate::native::owner::claim(&layout).unwrap();
    assert!(run(&service, &job).is_err());
    drop(lock);
    for contents in [b"partial".as_slice(), b"".as_slice()] {
        std::fs::write(layout.root.join(BLOCKER), contents).unwrap();
        assert!(run(&service, &job).is_err());
        assert!(crate::native::owner::claim(&layout).is_err());
        assert!(crate::native::start_lock(&layout).is_err());
    }
    std::fs::remove_file(layout.root.join(BLOCKER)).unwrap();
    std::os::unix::fs::symlink("missing", layout.root.join(BLOCKER)).unwrap();
    assert!(unblocked(&layout).is_err());
}

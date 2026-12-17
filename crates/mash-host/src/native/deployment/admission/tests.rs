use super::*;
use crate::native::{
    children,
    search::Search,
    state::{Child, Phase, State},
    tests::SETTINGS_TEXT,
};

fn stopped() -> (tempfile::TempDir, Layout, State) {
    let directory = tempfile::tempdir().unwrap();
    let layout = Layout::new(directory.path());
    layout.create().unwrap();
    std::fs::write(directory.path().join(crate::SETTINGS), SETTINGS_TEXT).unwrap();
    std::fs::write(layout.lock(), b"").unwrap();
    let ports = children::ports(SETTINGS_TEXT, false).unwrap();
    let mut state = State::new("test", ports, &Child::ORDER);
    let mut child = std::process::Command::new("true").spawn().unwrap();
    state.pid = child.id();
    child.wait().unwrap();
    for child in &mut state.children {
        child.phase = Phase::Stopped;
    }
    state.write(&layout).unwrap();
    (directory, layout, state)
}

#[test]
fn staging_persists_gate_in_every_native_server_launch_without_exposing_token() {
    let (directory, layout, _) = stopped();
    assert_eq!(arguments(&layout).unwrap(), Vec::<OsString>::new());
    let mut earlier = children::plan(
        &layout,
        SETTINGS_TEXT,
        Path::new("/candidate/mash-server"),
        None,
        &Search::Words,
        &[],
        "test",
    )
    .unwrap();
    let report = stage(directory.path(), &"a".repeat(40), &"b".repeat(32)).unwrap();
    bind(&mut earlier).unwrap();
    let server = earlier
        .launches
        .iter()
        .find(|launch| launch.child == Child::Server)
        .unwrap();
    assert!(
        server
            .arguments
            .iter()
            .any(|arg| arg == "--deployment-gate")
    );
    let receipt: DeploymentGate = serde_json::from_slice(
        &platform::durable::read(&layout.root.join("deployment/gate.json"), 4096).unwrap(),
    )
    .unwrap();
    assert_eq!(receipt.probe_token.len(), 64);
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains(&receipt.probe_token)
    );
    for _ in 0..2 {
        let plan = children::plan(
            &layout,
            SETTINGS_TEXT,
            Path::new("/candidate/mash-server"),
            None,
            &Search::Words,
            &[],
            "test",
        )
        .unwrap();
        for launch in plan.launches {
            let has_gate = launch
                .arguments
                .iter()
                .any(|arg| arg == "--deployment-gate");
            assert_eq!(has_gate, launch.child == Child::Server);
        }
    }
    platform::durable::remove_file(&layout.root.join("deployment/gate.json")).unwrap();
    assert_eq!(arguments(&layout).unwrap().len(), 2);
    assert!(stage(directory.path(), &"a".repeat(40), &"c".repeat(32)).is_err());
}

#[test]
fn staging_requires_owner_lock_and_acknowledged_stop_of_every_child() {
    let (directory, layout, mut state) = stopped();
    let starting = crate::native::start_lock(&layout).unwrap();
    assert!(stage(directory.path(), &"a".repeat(40), &"b".repeat(32)).is_err());
    drop(starting);
    let lock = platform::durable::lock(&layout.lock()).unwrap().unwrap();
    assert!(stage(directory.path(), &"a".repeat(40), &"b".repeat(32)).is_err());
    drop(lock);
    state.children[0].phase = Phase::Running;
    state.children[0].pid = Some(std::process::id());
    state.write(&layout).unwrap();
    assert!(stage(directory.path(), &"a".repeat(40), &"b".repeat(32)).is_err());
    state.children[0].phase = Phase::Stopped;
    state.write(&layout).unwrap();
    assert!(stage(directory.path(), &"a".repeat(40), &"b".repeat(32)).is_err());
    assert!(!layout.root.join("deployment").exists());
}

#[test]
fn pending_or_ambiguous_staging_cannot_be_overwritten_or_retried() {
    let (directory, layout, _) = stopped();
    stage(directory.path(), &"a".repeat(40), &"b".repeat(32)).unwrap();
    let path = layout.root.join("deployment/gate.json");
    let before = std::fs::read(&path).unwrap();
    for operation in ["b".repeat(32), "c".repeat(32)] {
        assert!(stage(directory.path(), &"a".repeat(40), &operation).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
    let mut receipt: DeploymentGate = serde_json::from_slice(&before).unwrap();
    receipt.phase = DeploymentPhase::Active;
    platform::durable::replace(&path, &serde_json::to_vec(&receipt).unwrap()).unwrap();
    assert!(stage(directory.path(), &"a".repeat(40), &"b".repeat(32)).is_err());
    stage(directory.path(), &"c".repeat(40), &"d".repeat(32)).unwrap();
}

#[test]
fn invalid_identifiers_and_gate_directory_fail_before_writing() {
    let (directory, layout, _) = stopped();
    assert!(stage(directory.path(), "abc", &"b".repeat(32)).is_err());
    assert!(stage(directory.path(), &"A".repeat(40), &"b".repeat(32)).is_err());
    assert!(stage(directory.path(), &"a".repeat(40), "bad").is_err());
    std::fs::write(layout.root.join("deployment"), b"wrong kind").unwrap();
    assert!(arguments(&layout).is_err());
}

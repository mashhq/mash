//! The Insights runtime of a service in containers: off until installed,
//! kept by a start once it is on, and kept on for a service that ran it
//! before it could be turned off.
use super::{Outcome, install, missing, uninstall};
use crate::core::stack::files::{SETTINGS, VERSION_FILE, setting};
use crate::core::stack::tests::Fixture;
use crate::core::stack::{remove, start, stop};

fn settings(fixture: &Fixture) -> String {
    std::fs::read_to_string(fixture.host.directory.join(SETTINGS)).unwrap()
}

/// Have the fixture's Docker list `running` as the stack's running services
/// and give its runtime's image `bytes`; every call is still recorded.
fn answering(fixture: &Fixture, running: &[&str], bytes: u64) {
    use std::os::unix::fs::PermissionsExt;
    let script = format!(
        "#!/bin/sh\necho \"docker $*\" >> \"{log}\"\ncase \"$*\" in\n  *' ps --services --status running') printf '{running}' ;;\n  'image inspect '*) [ {bytes} -gt 0 ] && echo {bytes} || exit 1 ;;\nesac\n",
        log = fixture.root.path().join("calls").display(),
        running = running.iter().fold(String::new(), |mut listed, name| {
            listed.push_str(name);
            listed.push_str("\\n");
            listed
        }),
    );
    let path = fixture.root.path().join("tools/docker");
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn ups(fixture: &Fixture) -> Vec<String> {
    fixture
        .calls()
        .into_iter()
        .filter(|call| call.contains(" up --detach"))
        .collect()
}

#[tokio::test]
async fn a_new_service_in_containers_starts_without_the_runtime_until_installed() {
    let fixture = Fixture::new(&["docker"], "none");
    start(&fixture.host).await.unwrap();
    let first = settings(&fixture);
    assert_eq!(setting(&first, "MASH_INSIGHTS"), Some("off"));
    assert_eq!(setting(&first, "COMPOSE_PROFILES"), None);
    assert_eq!(setting(&first, "MASH_INSIGHTS_URL"), None);
    // The image is named all the same: Compose reads the whole file.
    assert!(setting(&first, "MASH_INSIGHTS_IMAGE").is_some());
    assert!(!ups(&fixture)[0].contains("--profile"));
    assert!(
        missing(&fixture.host)
            .unwrap()
            .contains("mash insights install")
    );

    // Installed while the service is stopped: saved, and started with it.
    let calls = fixture.calls().len();
    let installed = install(&fixture.host).await.unwrap();
    assert_eq!(installed.outcome, Outcome::Installed);
    assert!(!installed.restarted);
    assert_eq!(installed.directory, None);
    assert!(ups(&fixture).len() == 1, "nothing was started");
    let on = settings(&fixture);
    assert_eq!(setting(&on, "MASH_INSIGHTS"), Some("on"));
    assert_eq!(setting(&on, "COMPOSE_PROFILES"), Some("insights"));
    assert_eq!(
        setting(&on, "MASH_INSIGHTS_URL"),
        Some("http://insights:8790")
    );
    assert_eq!(on.matches("MASH_INSIGHTS=").count(), 1);
    for name in [
        "MASH_NODE_TOKEN",
        "MASH_QDRANT_KEY",
        "MASH_RUNTIME",
        "MASH_PORT",
    ] {
        assert_eq!(setting(&on, name), setting(&first, name), "{name}");
    }
    assert!(fixture.calls().len() > calls);
    assert_eq!(missing(&fixture.host), None);
    assert_eq!(
        install(&fixture.host).await.unwrap().outcome,
        Outcome::Current
    );
    assert_eq!(settings(&fixture), on);

    // A later start keeps it and brings its container up.
    start(&fixture.host).await.unwrap();
    assert_eq!(settings(&fixture), on);
    let up = ups(&fixture).pop().unwrap();
    assert!(up.contains(" --profile insights up "), "{up}");
}

#[tokio::test]
async fn install_starts_the_runtime_in_a_running_service_and_repairs_a_stopped_one() {
    let fixture = Fixture::new(&["docker"], "none");
    start(&fixture.host).await.unwrap();
    answering(&fixture, &["postgres", "qdrant", "mash"], 0);
    let installed = install(&fixture.host).await.unwrap();
    assert_eq!(installed.outcome, Outcome::Installed);
    assert!(installed.restarted);
    let up = ups(&fixture).pop().unwrap();
    assert!(up.contains(" --profile insights up "), "{up}");
    // On, and its container not running while the service runs.
    let before = ups(&fixture).len();
    assert_eq!(
        install(&fixture.host).await.unwrap().outcome,
        Outcome::Repaired
    );
    assert_eq!(ups(&fixture).len(), before + 1);
    answering(&fixture, &["postgres", "qdrant", "insights", "mash"], 1_234);
    let current = install(&fixture.host).await.unwrap();
    assert_eq!(current.outcome, Outcome::Current);
    assert!(!current.restarted);
    assert_eq!(current.environment_bytes, 1_234);
    assert_eq!(ups(&fixture).len(), before + 1);
}

#[tokio::test]
async fn uninstall_removes_the_container_and_image_and_keeps_saved_reports() {
    let fixture = Fixture::new(&["docker"], "none");
    start(&fixture.host).await.unwrap();
    assert_eq!(
        uninstall(&fixture.host).await.unwrap().outcome,
        Outcome::NotInstalled
    );
    install(&fixture.host).await.unwrap();
    answering(
        &fixture,
        &["postgres", "qdrant", "insights", "mash"],
        5_000_000,
    );
    let calls = fixture.calls().len();
    let removed = uninstall(&fixture.host).await.unwrap();
    assert_eq!(removed.outcome, Outcome::Removed);
    assert!(removed.restarted);
    assert_eq!(removed.environment_bytes, 5_000_000);
    let made: Vec<String> = fixture.calls().split_off(calls);
    let position = |part: &str| made.iter().position(|call| call.contains(part));
    let rm = position(" --profile insights rm --stop --force insights").unwrap();
    let up = position(" up --detach").unwrap();
    let image = position("docker image rm ghcr.io/mashhq/mash-insights:").unwrap();
    assert!(rm < up && up < image, "{made:#?}");
    assert!(!made[up].contains("--profile"), "{}", made[up]);
    // Never a volume: saved reports are in one.
    assert!(
        !made
            .iter()
            .any(|call| call.contains("volume") || call.contains("--volumes"))
    );
    let off = settings(&fixture);
    assert_eq!(setting(&off, "MASH_INSIGHTS"), Some("off"));
    assert_eq!(setting(&off, "COMPOSE_PROFILES"), None);
    assert_eq!(setting(&off, "MASH_INSIGHTS_URL"), None);
    let calls = fixture.calls().len();
    assert_eq!(
        uninstall(&fixture.host).await.unwrap().outcome,
        Outcome::NotInstalled
    );
    assert_eq!(fixture.calls().len(), calls);
}

#[tokio::test]
async fn stop_and_removal_include_the_runtime_whether_it_is_on_or_not() {
    let fixture = Fixture::new(&["docker"], "none");
    start(&fixture.host).await.unwrap();
    stop(&fixture.host).await.unwrap();
    remove(&fixture.host).await.unwrap();
    let calls = fixture.calls();
    let compose = |verb: &str| {
        calls
            .iter()
            .rev()
            .find(|call| call.contains(" compose ") && call.contains(verb))
            .unwrap_or_else(|| panic!("no compose {verb} in {calls:#?}"))
    };
    let stopped = compose(" stop");
    let removed = compose(" down");
    assert!(stopped.ends_with(" --profile insights stop"), "{stopped}");
    assert!(
        removed.ends_with(" --profile insights down --remove-orphans"),
        "{removed}"
    );
}

#[tokio::test]
async fn a_service_that_ran_the_runtime_before_it_could_be_turned_off_keeps_it() {
    let fixture = Fixture::new(&["docker"], "none");
    start(&fixture.host).await.unwrap();
    // An earlier release wrote no choice, and always ran the runtime.
    let earlier: String = settings(&fixture)
        .lines()
        .filter(|line| !line.starts_with("MASH_INSIGHTS="))
        .fold(String::new(), |mut kept, line| {
            kept.push_str(line);
            kept.push('\n');
            kept
        });
    std::fs::write(fixture.host.directory.join(SETTINGS), &earlier).unwrap();
    std::fs::write(fixture.host.directory.join(VERSION_FILE), "0.0.1\n").unwrap();
    // Not turned on or off by a `mash` other than the service's release.
    let refused = uninstall(&fixture.host).await.unwrap_err();
    assert!(
        refused.error.message.contains("Run `mash services start`"),
        "{}",
        refused.error.message
    );
    assert_eq!(settings(&fixture), earlier);
    start(&fixture.host).await.unwrap();
    let kept = settings(&fixture);
    assert_eq!(setting(&kept, "MASH_INSIGHTS"), Some("on"));
    assert_eq!(setting(&kept, "COMPOSE_PROFILES"), Some("insights"));
    assert!(
        ups(&fixture)
            .pop()
            .unwrap()
            .contains(" --profile insights up ")
    );

    // Settings prepared by hand before a first start are a new service.
    let new = Fixture::new(&["docker"], "none");
    std::fs::create_dir_all(&new.host.directory).unwrap();
    std::fs::write(new.host.directory.join(SETTINGS), "MASH_PORT=9000\n").unwrap();
    start(&new.host).await.unwrap();
    assert_eq!(setting(&settings(&new), "MASH_INSIGHTS"), Some("off"));
}

//! Tests never write the person's own usage log. The check that matters runs
//! in a child process whose home is a temporary directory, so that a
//! regression writes there and not into a developer's real `~/.mash`.
use super::*;

#[test]
fn only_a_file_directly_in_mashs_own_directory_is_inside_it() {
    let directory = tempfile::tempdir().unwrap();
    let home = directory.path().join(".mash");
    std::fs::create_dir(&home).unwrap();
    for name in ["config.toml", "other.toml", FILE_NAME] {
        assert!(location::inside(&home.join(name), Some(&home)), "{name}");
    }
    // The same directory under another spelling is still that directory.
    let respelled = home.join("..").join(".mash").join("config.toml");
    assert!(location::inside(&respelled, Some(&home)));
    for elsewhere in [
        directory.path().join("config.toml"),
        home.join("service").join("config.toml"),
    ] {
        assert!(
            !location::inside(&elsewhere, Some(&home)),
            "{}",
            elsewhere.display()
        );
    }
    assert!(!location::inside(&home.join("config.toml"), None));
}

/// A log beside a named configuration needs no claim; this process, like
/// every test, has made none.
#[test]
fn a_test_keeps_a_log_beside_a_configuration_it_names() {
    let directory = tempfile::tempdir().unwrap();
    assert!(location::kept(&directory.path().join("config.toml")));
    let home = crate::platform::mash_home().unwrap();
    assert!(!location::kept(&home.join("config.toml")));
    assert!(!location::kept(&path_for(&home.join("config.toml"))));
}

/// Set by the parent test for its child: the temporary home.
#[cfg(unix)]
const HOME: &str = "MASH_TEST_USAGE_HOME";
/// Set when the child stands for the `mash` program and claims the log.
#[cfg(unix)]
const CLAIM: &str = "MASH_TEST_USAGE_CLAIM";

/// Run [`child`] in a process of its own whose home is `home`.
#[cfg(unix)]
fn run_child(home: &Path, claim: bool) {
    // libtest names a test without its crate.
    let name = concat!(module_path!(), "::child");
    let name = name.split_once("::").map_or(name, |(_, name)| name);
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", name, "--ignored", "--nocapture"])
        .env("HOME", home)
        .env(HOME, home)
        .env_remove("MASH_USAGE")
        .env_remove(CLAIM);
    if claim {
        command.env(CLAIM, "1");
    }
    let output = command.output().unwrap();
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && printed.contains("1 passed"),
        "the child test did not run and pass: {output:?}"
    );
}

/// What a test does when it serves calls without naming a configuration:
/// record, forget and change the log beside the default configuration.
#[cfg(unix)]
#[test]
#[ignore = "run by a_process_that_has_not_claimed_it_never_touches_the_log_in_mashs_own_directory, with a temporary home"]
fn child() {
    let Some(home) = std::env::var_os(HOME) else {
        return;
    };
    let configuration = crate::core::Paths::default().configuration().unwrap();
    assert_eq!(
        configuration,
        Path::new(&home).join(".mash").join("config.toml"),
        "the child's home is the temporary one"
    );
    let claimed = std::env::var_os(CLAIM).is_some();
    if claimed {
        claim_home_log();
    }
    record(
        &configuration,
        Started::now().call(Surface::Mcp, "search", serde_json::json!({"query": "x"})),
    );
    assert!(flush(std::time::Duration::from_secs(5)));
    assert_eq!(set_enabled(&configuration, true).is_ok(), claimed);
    assert!(enabled(&configuration).unwrap());
    assert_eq!(forget(&configuration, Forgotten::Chat("chat")).unwrap(), 0);
    assert_eq!(clear(&configuration).unwrap(), u64::from(claimed));
}

/// The bug this guards against: tests that served a dashboard or an MCP
/// connection with `Paths::default()` recorded their calls in the real
/// `~/.mash/usage.sqlite3`. A process that has not claimed that log leaves
/// Mash's own directory exactly as it found it, and the `mash` program, which
/// claims it, still records there.
#[cfg(unix)]
#[test]
fn a_process_that_has_not_claimed_it_never_touches_the_log_in_mashs_own_directory() {
    let directory = tempfile::tempdir().unwrap();
    let mash = directory.path().join(".mash");
    // The writer keeps no log until Mash's directory exists.
    std::fs::create_dir(&mash).unwrap();
    run_child(directory.path(), false);
    let left: Vec<_> = std::fs::read_dir(&mash)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert!(left.is_empty(), "an unclaimed process wrote {left:?}");

    // The same calls from a process that claimed the log are recorded, so the
    // check above can fail.
    run_child(directory.path(), true);
    assert!(mash.join(FILE_NAME).is_file());
}

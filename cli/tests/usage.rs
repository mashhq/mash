use super::*;

mod drain;

/// Every command a person or agent runs is one row in the usage log beside
/// the client state, with the arguments Clap parsed; `mash usage off` stops that and
/// `mash usage clear --yes` empties it.
fn calls(home: &Path) -> Vec<(String, Value, String)> {
    let log = home.join("usage.sqlite3");
    if !log.exists() {
        return Vec::new();
    }
    let connection = Connection::open(log).unwrap();
    let mut statement = connection
        .prepare("SELECT tool, arguments, surface FROM calls ORDER BY id")
        .unwrap();
    statement
        .query_map([], |row| {
            let arguments: String = row.get(1)?;
            Ok((
                row.get(0)?,
                serde_json::from_str(&arguments).unwrap(),
                row.get(2)?,
            ))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn mash(home: &Path, arguments: &[&str]) -> std::process::Output {
    mash_command()
        .args(arguments)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("MASH_CLIENT", "usage-test")
        .env("CLAUDE_CODE_SESSION_ID", "agent-session")
        .env_remove("MASH_USAGE")
        .env_remove("MASH_TRACE")
        .output()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_command_is_recorded_once_and_the_log_can_be_turned_off_and_cleared() {
    let fixture = super::service::Fixture::new().await;
    fixture.keep_usage_local();
    let home = fixture.path();
    let config = home.join("node.toml");
    let config = config.to_str().unwrap();

    let listed = mash(home, &["--config", config, "list-chats", "--limit", "3"]);
    assert!(listed.status.success(), "{listed:?}");
    let recorded = calls(home);
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    let (tool, arguments, surface) = &recorded[0];
    assert_eq!(tool, "list-chats");
    assert_eq!(surface, "cli");
    assert_eq!(arguments["limit"], "3");
    // Only flags given, never the group Clap makes for a flattened set of
    // them, which is named for its Rust struct (here `Request`).
    let mut keys: Vec<&str> = arguments
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["config", "limit"], "{arguments}");

    // `mash usage` itself is not a call to record.
    let off = mash(home, &["--config", config, "usage", "off"]);
    assert!(off.status.success(), "{off:?}");
    let answer: Value = serde_json::from_slice(&off.stdout).unwrap();
    assert_eq!(answer["recording"], false);
    let unrecorded = mash(home, &["--config", config, "list-chats"]);
    assert!(unrecorded.status.success(), "{unrecorded:?}");
    assert_eq!(calls(home).len(), 1, "nothing is recorded while off");

    // Clearing needs a confirmation it cannot ask for without a terminal.
    let refused = mash(home, &["--config", config, "usage", "clear"]);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--yes"));
    assert_eq!(calls(home).len(), 1);

    let cleared = mash(home, &["--config", config, "usage", "clear", "--yes"]);
    assert!(cleared.status.success(), "{cleared:?}");
    let answer: Value = serde_json::from_slice(&cleared.stdout).unwrap();
    assert_eq!(answer["deleted"], 1);
    assert_eq!(calls(home).len(), 0, "nothing is recorded while off");

    let enabled = mash(home, &["--config", config, "usage", "on"]);
    assert!(enabled.status.success(), "{enabled:?}");
    let resumed = mash(home, &["--config", config, "list-chats"]);
    assert!(resumed.status.success(), "{resumed:?}");
    assert_eq!(calls(home).len(), 1, "recording resumes: {resumed:?}");
    fixture.cleanup().await;
}

#[test]
fn mash_usage_0_records_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("missing.toml");
    mash_command()
        .args(["--config", config.to_str().unwrap(), "list-chats"])
        .env("HOME", directory.path())
        .env("MASH_USAGE", "0")
        .output()
        .unwrap();
    assert!(!directory.path().join("usage.sqlite3").exists());
}

/// Beside its arguments, a call records who made it, on which machine, and
/// what the core noted while serving it, even when the call fails.
#[test]
fn a_call_records_its_caller_its_machine_and_what_the_core_noted() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("node.toml");
    std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
    let listed = mash(
        directory.path(),
        &["--config", config.to_str().unwrap(), "list-chats"],
    );
    assert!(
        !listed.status.success(),
        "server is unconfigured: {listed:?}"
    );
    let log = Connection::open(directory.path().join("usage.sqlite3")).unwrap();
    let noted: (String, String, String, String, String) = log
        .query_row(
            "SELECT client, caller_session, platform, node, details FROM calls",
            [],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(noted.0, "usage-test");
    assert_eq!(noted.1, "agent-session");
    assert_eq!(
        noted.2,
        format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
    );
    assert!(!noted.3.is_empty(), "the machine is named");
    let details: Value = serde_json::from_str(&noted.4).unwrap();
    assert_eq!(details["operation"], "list_chats");
    assert!(details["core_ms"].is_u64(), "{details}");
    assert_eq!(details["settings"]["shared"], false, "{details}");
    assert!(details.get("index").is_none(), "no index yet: {details}");
    assert!(details.get("search").is_none(), "{details}");
}

/// Without `--config`, the program a person runs keeps its log in Mash's own
/// directory, beside the default configuration. Only this program does: a
/// process that merely links the library, as every in-process test does,
/// records nothing there (`usage::location_tests` in `mash-app`).
// Windows finds the home through the Known Folders API, not `HOME`.
#[cfg(unix)]
#[test]
fn a_command_that_names_no_configuration_is_recorded_in_mashs_own_directory() {
    let home = tempfile::tempdir().unwrap();
    let own = home.path().join(".mash");
    // The log is kept only once Mash's directory exists.
    std::fs::create_dir(&own).unwrap();
    mash(home.path(), &["list-chats"]);
    let recorded = calls(&own);
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    let (tool, _, surface) = &recorded[0];
    assert_eq!((tool.as_str(), surface.as_str()), ("list-chats", "cli"));
}

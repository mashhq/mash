//! `mash init` and the Mash service on this computer, with a stand-in
//! `docker` that answers every call and logs it.
use super::*;

fn stand_in_docker(home: &std::path::Path) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = home.join("bin/docker");
    let log = home.join("docker.log");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho \"$*\" >> '{}'\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    log
}

#[test]
fn init_starts_the_service_here_unless_it_needs_none_or_is_told_not_to() {
    let (root, env) = fixture(false);
    let home = root.path();
    let docker = stand_in_docker(home);
    let config = home.join(".mash/config.toml");

    // A script that must not start containers says so, and nothing changes.
    let (code, _, error) = mash(&env, &["init", "--yes", "--no-agents", "--no-services"]);
    assert_ne!(code, 0);
    assert_eq!(error["error"]["kind"], "configuration", "{error}");
    let message = error["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("`mash init` changed nothing."),
        "{message}"
    );
    assert!(message.contains("No Mash service is set up"), "{message}");
    assert!(!docker.exists(), "--no-services must not ask for a runtime");
    assert!(!config.exists());

    // Configuring without indexing needs no service.
    let saved = init(&env, &["--no-index", "--no-agents"]);
    assert_eq!(saved["config"]["written"], true);
    assert!(saved.get("service").is_none(), "{saved}");
    assert!(!docker.exists(), "--no-index must not ask for a runtime");
    let before = std::fs::read(&config).unwrap();

    // Otherwise the service is set up and started before anything is saved.
    // The stand-in starts nothing, so the check that follows finds no service.
    let (code, _, error) = mash(&env, &["init", "--yes", "--no-agents"]);
    assert_ne!(code, 0, "{error}");
    let calls = std::fs::read_to_string(&docker).unwrap();
    assert!(
        calls.starts_with("compose --progress json version\ninfo\n"),
        "{calls}"
    );
    let up = calls.lines().last().unwrap();
    assert!(
        up.starts_with("compose --progress json --project-directory "),
        "{up}"
    );
    assert!(up.ends_with(" up --detach --wait --wait-timeout 900 --remove-orphans"));
    assert!(home.join(".mash/service/.env").exists());
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("changed nothing")
    );
    assert_eq!(std::fs::read(&config).unwrap(), before);

    // A configured service is used as it is: no runtime is asked.
    configure_search_service(home, "http://127.0.0.1:9");
    let (code, _, error) = mash(&env, &["init", "--yes", "--no-agents"]);
    assert_ne!(code, 0);
    assert!(error.to_string().contains("127.0.0.1:9"), "{error}");
    assert_eq!(std::fs::read_to_string(&docker).unwrap(), calls);
}

#[test]
fn init_without_a_container_runtime_changes_nothing_and_says_how_to_get_one() {
    let (root, mut env) = fixture(false);
    let home = root.path();
    // Only the stand-in agents are on the PATH: no Docker, no Podman.
    env.retain(|(name, _)| *name != "PATH");
    env.push(("PATH", home.join("bin").display().to_string()));
    let (code, stdout, error) = mash(&env, &["init", "--yes"]);
    assert_ne!(code, 0);
    assert!(stdout.is_null(), "{stdout}");
    assert_eq!(error["error"]["kind"], "configuration", "{error}");
    let message = error["error"]["message"].as_str().unwrap();
    assert!(
        message.starts_with("`mash init` changed nothing."),
        "{message}"
    );
    assert!(
        message.contains("is to run with Docker, and Docker is not installed"),
        "{message}"
    );
    assert!(message.contains("docs.docker.com"), "{message}");
    assert!(message.ends_with("run `mash init` again."), "{message}");
    assert!(!home.join(".mash").exists());
    assert!(!home.join("calls.log").exists());
}

/// The Insights runtime is installed into a service: with none set up the
/// command says what to run first, and downloads nothing.
#[test]
fn insights_commands_need_a_service_and_leave_a_computer_without_one_alone() {
    let (root, env) = fixture(false);
    let home = root.path();
    let (code, stdout, error) = mash(&env, &["insights", "install"]);
    assert_ne!(code, 0);
    assert!(stdout.is_null(), "{stdout}");
    assert_eq!(error["error"]["kind"], "configuration", "{error}");
    let message = error["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("Run `mash services start` or `mash init` first"),
        "{message}"
    );
    let (code, removed, _) = mash(&env, &["insights", "uninstall"]);
    assert_eq!(code, 0);
    assert_eq!(removed["outcome"], "not_installed", "{removed}");
    assert!(!home.join(".mash/service").exists());
}

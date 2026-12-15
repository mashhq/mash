use super::*;
#[cfg(unix)]
use std::path::Path;

/// A host whose container runtime is a script: it records each call and
/// answers the way `behaviour` says for the calls named in it.
#[cfg(unix)]
pub(in crate::core) struct Fixture {
    pub(in crate::core) root: tempfile::TempDir,
    pub(in crate::core) host: Host,
}

#[cfg(unix)]
impl Fixture {
    /// `programs` are the runtimes on the PATH; `failing` is a shell pattern
    /// of argument lists that exit unsuccessfully.
    pub(in crate::core) fn new(programs: &[&str], failing: &str) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let tools = root.path().join("tools");
        std::fs::create_dir(&tools).unwrap();
        for program in programs {
            let script = format!(
                "#!/bin/sh\necho \"{program} $*\" >> \"{log}\"\ncase \"$*\" in {failing}) exit 1 ;; esac\n",
                log = root.path().join("calls").display(),
            );
            let path = tools.join(program);
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let host = Host {
            directory: root.path().join("service"),
            path: tools.into_os_string(),
            tokens: root.path().join("node.env"),
            first_port: || 8787,
            // A system where a new service runs in containers.
            platform: Platform::Windows,
            preferred: None,
            supervisor: false,
            service_name: None,
            owner_program: root.path().join("tools/mash"),
            server_program: root.path().join("tools/mash-server"),
            annotation: || None,
        };
        Self { root, host }
    }

    pub(in crate::core) fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.root.path().join("calls"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn settings(&self) -> String {
        std::fs::read_to_string(self.host.directory.join(SETTINGS)).unwrap()
    }
}

#[cfg(unix)]
#[tokio::test]
async fn stack_first_start_writes_private_credentials_starts_and_saves_the_token() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new(&["docker"], "none");
    let started = start(&fixture.host).await.unwrap();
    assert_eq!(started.outcome, StartOutcome::Installed);
    assert_eq!(started.runtime, Runtime::Docker);
    assert_eq!(started.url, "http://127.0.0.1:8787");
    assert_eq!(
        (started.group_id.as_str(), started.node_id.as_str()),
        ("personal", "desktop")
    );
    let settings = fixture.settings();
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        setting(&settings, "MASH_SERVER_IMAGE").unwrap(),
        format!("ghcr.io/mashhq/mash-server:{version}")
    );
    assert_eq!(
        setting(&settings, "MASH_INSIGHTS_IMAGE").unwrap(),
        format!("ghcr.io/mashhq/mash-insights:{version}")
    );
    // The Compose file pins stock PostgreSQL, so the settings name no image.
    assert_eq!(setting(&settings, "MASH_POSTGRES_IMAGE"), None);
    let secrets: std::collections::BTreeSet<_> = SECRETS
        .iter()
        .map(|name| setting(&settings, name).unwrap())
        .collect();
    assert_eq!(secrets.len(), 4, "each credential is its own");
    for secret in &secrets {
        assert_eq!(secret.len(), 64);
        assert!(secret.bytes().all(|byte| byte.is_ascii_hexdigit()));
    }
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&fixture.host.directory.join(SETTINGS)), 0o600);
    assert_eq!(mode(&fixture.host.directory), 0o700);
    // The Compose file is the repository's own, and it names images only.
    let compose = std::fs::read_to_string(fixture.host.directory.join("compose.yaml")).unwrap();
    assert!(compose.contains("${MASH_SERVER_IMAGE:?"));
    assert!(!compose.contains("build:"));
    assert!(compose.contains("postgres:19.0-alpine@sha256:"));
    assert!(!compose.contains("timescaledb:"));
    for name in ["server.toml", "postgres-init.sh"] {
        assert!(fixture.host.directory.join(name).is_file(), "{name}");
    }
    // The runtime was probed, then asked to bring the stack up and wait.
    let calls = fixture.calls();
    assert_eq!(calls[0], "docker compose --progress json version");
    assert_eq!(calls[1], "docker info");
    let up = calls.last().unwrap();
    assert!(
        up.starts_with("docker compose --progress json --project-directory "),
        "{up}"
    );
    assert!(up.ends_with(" up --detach --wait --wait-timeout 900 --remove-orphans"));
    // This machine's token is where Mash, apps and services read it.
    let saved = std::fs::read_to_string(&fixture.host.tokens).unwrap();
    assert_eq!(
        saved,
        format!("MASH_NODE_TOKEN={}\n", setting(&settings, TOKEN).unwrap())
    );
    assert_eq!(mode(&fixture.host.tokens), 0o600);
    // `mash init` is offered this connection.
    let connection = local_connection(&fixture.host).unwrap();
    assert_eq!(connection.api_url, "http://127.0.0.1:8787");
    assert_eq!(connection.token_env, "MASH_NODE_TOKEN");
}

#[cfg(unix)]
#[tokio::test]
async fn stack_restart_changes_nothing_and_an_upgrade_keeps_credentials_and_address() {
    let fixture = Fixture::new(&["docker"], "none");
    start(&fixture.host).await.unwrap();
    let first = fixture.settings();
    let again = start(&fixture.host).await.unwrap();
    assert_eq!(again.outcome, StartOutcome::Started);
    assert_eq!(fixture.settings(), first);
    // An earlier release left its version and a changed address behind.
    let edited = first
        .replace(
            "MASH_PORT=8787",
            "MASH_PORT=9000\nMASH_POSTGRES_MEMORY=6g\nMASH_EMBEDDINGS=remote\nMASH_EMBEDDINGS_URL=https://w.example\nMASH_EMBEDDING_TOKEN=worker-secret",
        )
        .replace("MASH_BIND_ADDRESS=127.0.0.1", "MASH_BIND_ADDRESS=0.0.0.0")
        .replace(&format!(":{}", env!("CARGO_PKG_VERSION")), ":0.0.1");
    std::fs::write(fixture.host.directory.join(SETTINGS), &edited).unwrap();
    std::fs::write(fixture.host.directory.join(VERSION_FILE), "0.0.1\n").unwrap();
    let upgraded = start(&fixture.host).await.unwrap();
    assert_eq!(upgraded.outcome, StartOutcome::Upgraded);
    // Reached on this computer by loopback, at the port the user chose.
    assert_eq!(upgraded.url, "http://127.0.0.1:9000");
    let after = fixture.settings();
    for kept in [
        "MASH_POSTGRES_MEMORY=6g",
        "MASH_EMBEDDINGS=remote",
        "MASH_EMBEDDINGS_URL=https://w.example",
        "MASH_EMBEDDING_TOKEN=worker-secret",
    ] {
        assert!(after.contains(kept), "{kept}");
    }
    for name in SECRETS {
        assert_eq!(setting(&after, name), setting(&first, name), "{name}");
    }
    assert_eq!(setting(&after, "MASH_BIND_ADDRESS"), Some("0.0.0.0"));
    assert_eq!(
        setting(&after, "MASH_SERVER_IMAGE").unwrap(),
        format!("ghcr.io/mashhq/mash-server:{}", env!("CARGO_PKG_VERSION"))
    );
}

#[cfg(unix)]
#[tokio::test]
async fn stack_names_the_missing_or_silent_runtime_and_changes_nothing() {
    let none = Fixture::new(&[], "none");
    let error = start(&none.host).await.unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
    assert!(
        error
            .error
            .message
            .contains("neither Docker nor Podman is installed")
    );
    assert!(!none.host.directory.exists());

    // Docker is installed but its daemon does not answer.
    let silent = Fixture::new(&["docker"], "info");
    let error = start(&silent.host).await.unwrap_err();
    assert!(
        error
            .error
            .message
            .contains("Docker is installed but is not answering")
    );
    assert!(!silent.host.directory.exists());

    // Podman serves when Docker is absent, or present and silent.
    let podman = Fixture::new(&["docker", "podman"], "info");
    let script = std::fs::read_to_string(podman.root.path().join("tools/podman")).unwrap();
    std::fs::write(
        podman.root.path().join("tools/podman"),
        script.replace("info) exit 1", "never) exit 1"),
    )
    .unwrap();
    let started = start(&podman.host).await.unwrap();
    assert_eq!(started.runtime, Runtime::Podman);
    assert!(
        podman
            .calls()
            .last()
            .unwrap()
            .starts_with("podman compose ")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn stack_failed_start_keeps_its_files_and_saves_no_token() {
    let fixture = Fixture::new(&["docker"], "*' up '*");
    let error = start(&fixture.host).await.unwrap_err();
    assert!(error.error.message.contains("did not start"));
    assert!(error.error.message.contains("Nothing was deleted"));
    // The credentials stay for the next attempt, which must reuse them.
    let settings = fixture.settings();
    assert!(!fixture.host.tokens.exists());
    let script = fixture.root.path().join("tools/docker");
    let text = std::fs::read_to_string(&script).unwrap();
    std::fs::write(&script, text.replace("*' up '*", "never")).unwrap();
    let started = start(&fixture.host).await.unwrap();
    assert_eq!(started.outcome, StartOutcome::Started);
    assert_eq!(fixture.settings(), settings);
}

#[cfg(unix)]
#[tokio::test]
async fn stack_stop_stops_containers_and_keeps_everything() {
    let fixture = Fixture::new(&["docker"], "none");
    // Nothing to stop needs no container runtime at all.
    let nothing = stop(&fixture.host).await.unwrap();
    assert_eq!(nothing.outcome, StopOutcome::NotInstalled);
    assert_eq!(fixture.calls(), Vec::<String>::new());
    start(&fixture.host).await.unwrap();
    let settings = fixture.settings();
    let stopped = stop(&fixture.host).await.unwrap();
    assert_eq!(stopped.outcome, StopOutcome::Stopped);
    assert!(fixture.calls().last().unwrap().ends_with(" stop"));
    assert_eq!(fixture.settings(), settings);
    assert!(fixture.host.tokens.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn stack_removal_for_uninstall_keeps_volumes_and_settings() {
    let fixture = Fixture::new(&["docker"], "none");
    assert!(!installed(&fixture.host));
    start(&fixture.host).await.unwrap();
    assert!(installed(&fixture.host));
    remove(&fixture.host).await.unwrap();
    let down = fixture.calls().pop().unwrap();
    assert!(down.ends_with(" down --remove-orphans"), "{down}");
    // Never with `--volumes`: that is the one thing that deletes history.
    assert!(
        !fixture
            .calls()
            .iter()
            .any(|call| call.contains("--volumes"))
    );
    assert!(installed(&fixture.host));
}

#[test]
fn stack_settings_reader_takes_the_last_nonempty_value() {
    let settings = "MASH_PORT=1\n# MASH_PORT=2\nMASH_PORT=3\nMASH_NODE_TOKEN=\n";
    assert_eq!(setting(settings, "MASH_PORT"), Some("3"));
    assert_eq!(setting(settings, "MASH_NODE_TOKEN"), None);
    assert_eq!(setting(settings, "MASH"), None);
    assert_eq!(
        url("MASH_BIND_ADDRESS=100.64.0.7\n"),
        "http://100.64.0.7:8787"
    );
}

/// Found setting up a computer where another program had the usual port:
/// the first start failed until its settings file was edited by hand.
#[cfg(unix)]
#[tokio::test]
async fn stack_first_start_takes_a_free_port_and_later_starts_keep_it() {
    let mut fixture = Fixture::new(&["docker"], "none");
    fixture.host.first_port = || 8789;
    let started = start(&fixture.host).await.unwrap();
    assert_eq!(started.url, "http://127.0.0.1:8789");
    assert_eq!(
        local_connection(&fixture.host).unwrap().api_url,
        started.url
    );
    fixture.host.first_port = || 8795;
    assert_eq!(start(&fixture.host).await.unwrap().url, started.url);
}

#[test]
fn stack_free_port_skips_one_that_is_taken() {
    let taken = (PORT..PORT + 10)
        .find_map(|port| std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).ok());
    // Whatever this computer already uses, the answer is free or the usual port.
    let port = free_port();
    assert!((PORT..PORT + 10).contains(&port));
    if let Some(listener) = &taken {
        assert_ne!(port, listener.local_addr().unwrap().port());
    }
}

/// `podman-compose` and Compose before 2.21 have no events format: the start
/// then runs as it did, with Compose's own output.
#[cfg(unix)]
#[tokio::test]
async fn stack_start_asks_for_events_only_from_a_compose_that_has_them() {
    let fixture = Fixture::new(&["podman"], "*progress*");
    let started = start(&fixture.host).await.unwrap();
    assert_eq!(started.runtime, Runtime::Podman);
    let calls = fixture.calls();
    assert_eq!(
        calls[..3],
        [
            "podman compose --progress json version",
            "podman compose version",
            "podman info"
        ]
    );
    let up = calls.last().unwrap();
    assert!(
        up.starts_with("podman compose --project-directory "),
        "{up}"
    );
    assert!(up.ends_with(" up --detach --wait --wait-timeout 900 --remove-orphans"));
}

#[cfg(unix)]
#[tokio::test]
async fn stack_failed_start_says_what_compose_said_and_keeps_its_output() {
    let fixture = Fixture::new(&["docker"], "none");
    let script = fixture.root.path().join("tools/docker");
    let sample = fixture.root.path().join("sample");
    std::fs::write(&sample, include_str!("progress/docker-failed-pull.jsonl")).unwrap();
    let mut text = std::fs::read_to_string(&script).unwrap();
    let fails = format!(
        "case \"$*\" in *' up '*) cat '{}' >&2; exit 1 ;; esac\n",
        sample.display()
    );
    text.push_str(&fails);
    std::fs::write(&script, text).unwrap();
    let message = start(&fixture.host).await.unwrap_err().error.message;
    assert!(
        message.starts_with(
            "The Mash service did not start. Docker said: Error response from daemon: failed to resolve reference"
        ),
        "{message}"
    );
    let log = fixture.host.directory.join("start.log");
    assert!(message.contains(&log.display().to_string()), "{message}");
    assert!(message.contains("run `mash services start` again"));
    assert_eq!(
        std::fs::read_to_string(log).unwrap(),
        include_str!("progress/docker-failed-pull.jsonl")
    );
    assert!(!fixture.host.tokens.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn stack_upgrade_from_a_timescaledb_release_starts_a_new_database() {
    let fixture = Fixture::new(&["docker"], "none");
    assert!(!start_prepared(&fixture).await);
    // An earlier release left settings naming its database image, and the
    // file only that image used.
    let earlier = format!(
        "{}MASH_POSTGRES_IMAGE=ghcr.io/mashhq/mash-postgres:0.4.2\n",
        fixture.settings()
    );
    std::fs::write(fixture.host.directory.join(SETTINGS), &earlier).unwrap();
    std::fs::write(fixture.host.directory.join(VERSION_FILE), "0.4.2\n").unwrap();
    std::fs::write(
        fixture.host.directory.join("timescaledb-init.sql"),
        "-- old",
    )
    .unwrap();
    assert!(start_prepared(&fixture).await);
    let after = fixture.settings();
    assert_eq!(setting(&after, "MASH_POSTGRES_IMAGE"), None);
    for name in SECRETS {
        assert_eq!(setting(&after, name), setting(&earlier, name), "{name}");
    }
    assert!(!fixture.host.directory.join("timescaledb-init.sql").exists());
    // Its volumes are not the ones this release mounts, so they stay as they were.
    let compose = std::fs::read_to_string(fixture.host.directory.join("compose.yaml")).unwrap();
    assert!(compose.contains("- history:/var/lib/postgresql\n"));
    assert!(compose.contains("- search:/qdrant/storage"));
    assert!(!compose.contains("- postgres:/var/lib/postgresql/data"));
    assert!(NEW_DATABASE.contains("mash_postgres") && NEW_DATABASE.contains("mash index"));
    // Said once.
    assert!(!start_prepared(&fixture).await);
}

/// Prepare a start and say whether it begins a new database.
#[cfg(unix)]
async fn start_prepared(fixture: &Fixture) -> bool {
    prepare(&fixture.host, env!("CARGO_PKG_VERSION"), None)
        .await
        .unwrap()
        .new_database
}

/// A new service in containers records which runtime it runs in, and is not
/// moved to another afterwards.
#[cfg(unix)]
#[tokio::test]
async fn stack_saves_its_runtime_and_refuses_another() {
    let fixture = Fixture::new(&["docker", "podman"], "none");
    start(&fixture.host).await.unwrap();
    let settings = fixture.settings();
    assert_eq!(setting(&settings, "MASH_RUNTIME"), Some("docker"));
    let calls = fixture.calls().len();
    for choice in [Choice::Podman, Choice::Native] {
        let error = start_with(&fixture.host, choice).await.unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
        assert!(
            error.error.message.contains("was set up with Docker"),
            "{}",
            error.error.message
        );
    }
    // Refused before anything ran or was written.
    assert_eq!(fixture.calls().len(), calls);
    assert_eq!(fixture.settings(), settings);
    assert_eq!(
        start_with(&fixture.host, Choice::Docker)
            .await
            .unwrap()
            .runtime,
        Runtime::Docker
    );
    // Only the saved runtime is asked from then on, also to stop.
    stop(&fixture.host).await.unwrap();
    assert!(
        fixture.calls()[calls..]
            .iter()
            .all(|call| call.starts_with("docker "))
    );
}

/// A service an earlier release set up has no runtime in its settings: it
/// runs in whichever container runtime answers, as before.
#[cfg(unix)]
#[tokio::test]
async fn stack_from_before_runtimes_were_saved_stays_as_it_is() {
    let fixture = Fixture::new(&["podman"], "none");
    start(&fixture.host).await.unwrap();
    let earlier = fixture.settings().replace("MASH_RUNTIME=podman\n", "");
    std::fs::write(fixture.host.directory.join(SETTINGS), &earlier).unwrap();
    let mut linux = Fixture::new(&["podman"], "none");
    linux.host.directory = fixture.host.directory.clone();
    linux.host.tokens = fixture.host.tokens.clone();
    linux.host.platform = Platform::LinuxX86_64;
    let started = start(&linux.host).await.unwrap();
    assert_eq!(started.runtime, Runtime::Podman);
    assert_eq!(fixture.settings(), earlier);
    let error = start_with(&linux.host, Choice::Native).await.unwrap_err();
    assert!(
        error
            .error
            .message
            .contains("was set up with a container runtime")
    );
}

/// The settings of a service without containers: no images, the ports of
/// its programs chosen free once and kept, the same credentials.
#[cfg(unix)]
#[tokio::test]
async fn stack_native_settings_keep_their_ports_and_credentials() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new(&[], "none");
    let version = env!("CARGO_PKG_VERSION");
    let first = prepare(&fixture.host, version, Some(Runtime::Native))
        .await
        .unwrap();
    assert_eq!(first.outcome, StartOutcome::Installed);
    assert!(!first.new_database);
    let settings = fixture.settings();
    assert_eq!(settings, first.settings);
    assert_eq!(setting(&settings, "MASH_RUNTIME"), Some("native"));
    assert!(!settings.contains("_IMAGE="), "{settings}");
    assert_eq!(setting(&settings, "MASH_PORT"), Some("8787"));
    let ports: std::collections::BTreeSet<u16> = files::NATIVE_PORTS
        .iter()
        .map(|name| setting(&settings, name).unwrap().parse().unwrap())
        .collect();
    assert_eq!(ports.len(), 3, "each program has its own port");
    for name in SECRETS {
        assert_eq!(setting(&settings, name).unwrap().len(), 64, "{name}");
    }
    let mode = std::fs::metadata(fixture.host.directory.join(SETTINGS))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // No Compose files: nothing here runs containers.
    for name in ["compose.yaml", "server.toml", "postgres-init.sh"] {
        assert!(!fixture.host.directory.join(name).exists(), "{name}");
    }
    let again = prepare(&fixture.host, version, Some(Runtime::Native))
        .await
        .unwrap();
    assert_eq!(again.outcome, StartOutcome::Started);
    assert_eq!(again.settings, settings);
    assert_eq!(
        local_connection(&fixture.host).unwrap().api_url,
        "http://127.0.0.1:8787"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn stack_native_is_refused_on_windows_before_anything_is_written() {
    let fixture = Fixture::new(&["docker"], "none");
    let error = start_with(&fixture.host, Choice::Native).await.unwrap_err();
    assert!(
        error.error.message.contains("WSL 2"),
        "{}",
        error.error.message
    );
    assert!(!fixture.host.directory.exists());
    assert_eq!(fixture.calls(), Vec::<String>::new());
    // `auto` there is a container runtime, as it always was.
    assert_eq!(start(&fixture.host).await.unwrap().runtime, Runtime::Docker);
}

#[cfg(unix)]
#[tokio::test]
async fn stack_is_refused_on_an_intel_mac_with_any_runtime_before_anything_is_written() {
    let mut fixture = Fixture::new(&["docker", "podman"], "none");
    fixture.host.platform = Platform::MacosX86_64;
    for choice in [Choice::Auto, Choice::Native, Choice::Docker, Choice::Podman] {
        let error = start_with(&fixture.host, choice).await.unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
        assert!(
            error.error.message.contains("macOS on Apple silicon only"),
            "{}",
            error.error.message
        );
    }
    // A command that starts the service on the way, such as `mash init`.
    let error = start_from(&fixture.host, "mash init").await.unwrap_err();
    assert!(error.error.message.contains("Apple silicon only"));
    assert!(!fixture.host.directory.exists());
    assert_eq!(fixture.calls(), Vec::<String>::new());
}

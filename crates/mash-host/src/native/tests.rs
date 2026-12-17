//! The native runtime with stand-in programs: shell scripts in place of
//! `PostgreSQL`, Qdrant and the Mash server, and a local HTTP server in place
//! of the publishers' releases. The real programs are exercised by
//! `tools/native-service-check.sh`.
use super::install::Source;
use super::layout::Layout;
use super::owner::{Launch, Plan, Policy};
use super::release::{Asset, Program};
use super::search::Search;
use super::state::{Child, Phase, Ports, State};
use super::*;
use crate::Platform;
use crate::platform::daemon::Signal;
use crate::service::Supervisor;
use sha2::Digest as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The programs of a service with no Insights runtime installed.
const THREE: [Child; 3] = [Child::Postgres, Child::Qdrant, Child::Server];

pub(super) fn script(path: &Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub(super) fn lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

pub(super) async fn until(what: &str, mut met: impl FnMut() -> bool) {
    let began = Instant::now();
    while !met() {
        assert!(began.elapsed() < Duration::from_secs(30), "never: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

// --- Pinned downloads -----------------------------------------------------

/// A `.tar.gz` holding `files` (path, contents), each executable.
fn archive(files: &[(&str, &str)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for (path, contents) in files {
        let mut header = tar::Header::new_gnu();
        // Written as it is, so a test can name a place outside the archive.
        header.as_gnu_mut().unwrap().name[..path.len()].copy_from_slice(path.as_bytes());
        header.set_size(contents.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append(&header, contents.as_bytes()).unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// Serve `body` for every request and return the address to ask.
async fn serve(body: Vec<u8>, status: u16) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = axum::Router::new().fallback(move || {
        let body = body.clone();
        async move { (axum::http::StatusCode::from_u16(status).unwrap(), body) }
    });
    tokio::spawn(async move { axum::serve(listener, app).await });
    base
}

fn source(base: String, body: &[u8], size: u64, sha256: Option<&str>) -> Source {
    let digest = hex::encode(sha2::Sha256::digest(body));
    Source {
        program: Program::Postgres,
        base,
        asset: Asset {
            name: "postgresql.tar.gz",
            size,
            sha256: Box::leak(sha256.unwrap_or(&digest).to_owned().into_boxed_str()),
        },
    }
}

const POSTGRES_FILES: [(&str, &str); 7] = [
    ("postgresql-19/bin/postgres", "#!/bin/sh\n"),
    ("postgresql-19/bin/initdb", "#!/bin/sh\n"),
    ("postgresql-19/bin/psql", "#!/bin/sh\n"),
    ("postgresql-19/bin/pg_isready", "#!/bin/sh\n"),
    ("postgresql-19/bin/pg_dump", "#!/bin/sh\n"),
    ("postgresql-19/bin/pg_restore", "#!/bin/sh\n"),
    ("postgresql-19/bin/pg_upgrade", "#!/bin/sh\n"),
];

fn entries(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_verified_download_is_unpacked_into_its_own_directory_and_reused() {
    let root = tempfile::tempdir().unwrap();
    let body = archive(&POSTGRES_FILES);
    let source = source(
        serve(body.clone(), 200).await,
        &body,
        body.len() as u64,
        None,
    );
    assert!(!source.installed(root.path()));
    let mut most = 0;
    source
        .install(root.path(), &mut |bytes| most = bytes)
        .await
        .unwrap();
    assert_eq!(most, body.len() as u64);
    assert!(source.installed(root.path()));
    // The archive's own top directory is not kept, and no staging is left.
    assert_eq!(entries(root.path()), ["postgresql-19.0.0"]);
    let postgres = root.path().join("postgresql-19.0.0/bin/postgres");
    assert_eq!(
        std::fs::metadata(postgres).unwrap().permissions().mode() & 0o111,
        0o111
    );
    // A newer release's pins sit beside the old until a start has worked.
    std::fs::create_dir(root.path().join("postgresql-17.12.0")).unwrap();
    std::fs::create_dir(root.path().join(".download-abc")).unwrap();
    std::fs::create_dir(root.path().join("qdrant-1.20.0")).unwrap();
    install::remove_staging(root.path());
    assert_eq!(
        entries(root.path()),
        ["postgresql-17.12.0", "postgresql-19.0.0", "qdrant-1.20.0"]
    );
    install::remove_others(root.path());
    assert_eq!(entries(root.path()), ["postgresql-19.0.0", "qdrant-1.20.0"]);
}

#[tokio::test]
async fn a_download_that_fails_verification_leaves_nothing_installed() {
    let body = archive(&POSTGRES_FILES);
    let size = body.len() as u64;
    let incomplete = archive(&POSTGRES_FILES[..2]);
    let escaping = archive(&[("../outside", "x")]);
    let cases: Vec<(Source, &str)> = vec![
        (
            source(
                serve(body.clone(), 200).await,
                &body,
                size,
                Some(&"0".repeat(64)),
            ),
            "is not the pinned PostgreSQL 19.0 (SHA-256",
        ),
        (
            source(serve(body.clone(), 200).await, &body, size + 1, None),
            "bytes instead of",
        ),
        (
            source(serve(body.clone(), 404).await, &body, size, None),
            "Could not download PostgreSQL 19.0",
        ),
        (
            source("http://127.0.0.1:1".to_owned(), &body, size, None),
            "Check that this computer reaches GitHub",
        ),
        (
            source(
                serve(incomplete.clone(), 200).await,
                &incomplete,
                incomplete.len() as u64,
                None,
            ),
            "holds no bin/psql",
        ),
        (
            source(
                serve(b"not an archive".to_vec(), 200).await,
                b"not an archive",
                14,
                None,
            ),
            "Could not unpack",
        ),
        (
            source(
                serve(escaping.clone(), 200).await,
                &escaping,
                escaping.len() as u64,
                None,
            ),
            "Could not unpack",
        ),
    ];
    for (source, said) in cases {
        let root = tempfile::tempdir().unwrap();
        let programs = root.path().join("programs");
        std::fs::create_dir(&programs).unwrap();
        let error = source.install(&programs, &mut |_| {}).await.unwrap_err();
        assert!(
            error.error.message.contains(said),
            "{}",
            error.error.message
        );
        assert!(
            error.error.message.contains("othing was installed"),
            "{}",
            error.error.message
        );
        assert!(!source.installed(&programs));
        assert_eq!(entries(&programs), Vec::<String>::new(), "{said}");
        assert_eq!(entries(root.path()), ["programs"], "{said}");
    }
}

#[test]
fn every_supported_platform_has_both_programs_pinned() {
    for platform in [
        Platform::LinuxX86_64,
        Platform::LinuxAarch64,
        Platform::MacosAarch64,
    ] {
        let sources = Source::pinned(platform).unwrap();
        assert_eq!(sources.len(), 2);
        for source in sources {
            assert_eq!(source.asset.sha256.len(), 64);
            assert!(source.asset.name.ends_with(".tar.gz"));
            assert!(source.base.starts_with("https://github.com/"));
        }
    }
    for platform in [Platform::Windows, Platform::MacosX86_64, Platform::Other] {
        assert!(Source::pinned(platform).is_none());
    }
}

// --- The history database -------------------------------------------------

struct Tools {
    root: tempfile::TempDir,
    layout: Layout,
}

impl Tools {
    /// Stand-ins for the pinned `PostgreSQL` tools, each recording its call.
    fn new(psql: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout::new(root.path());
        layout.create().unwrap();
        let calls = root.path().join("calls");
        let bin = root.path().join("postgresql/bin");
        let record = |name: &str| format!("echo \"{name} $*\" >> '{}'", calls.display());
        script(
            &bin.join("initdb"),
            &format!(
                "{}\nmkdir -p \"$2\" && echo 19 > \"$2/PG_VERSION\"\nfor a in \"$@\"; do case $a in --pwfile=*) cat \"${{a#--pwfile=}}\" > '{}' ;; esac; done",
                record("initdb"),
                root.path().join("password-read").display()
            ),
        );
        script(
            &bin.join("postgres"),
            &format!(
                "{}\ntrap 'echo \"postgres stopped\" >> \"{}\"; exit 0' INT\nwhile :; do sleep 0.02; done",
                record("postgres"),
                calls.display()
            ),
        );
        script(&bin.join("pg_isready"), "exit 0");
        script(
            &bin.join("psql"),
            &format!(
                "{}\necho \"psql env ${{PGPASSWORD}} ${{MASH_ANALYTICS_POSTGRES_PASSWORD}} ${{PGDATA:-unset}}\" >> '{}'\ncat \"${{8#--file=}}\" > '{}'\n{psql}",
                record("psql"),
                calls.display(),
                root.path().join("schema-read").display()
            ),
        );
        Self { root, layout }
    }

    fn database(&self) -> database::Database<'_> {
        database::Database {
            layout: &self.layout,
            program: self.root.path().join("postgresql"),
            port: 5999,
            password: "writer-secret",
            reader_password: "reader-secret",
        }
    }

    fn calls(&self) -> Vec<String> {
        lines(&self.root.path().join("calls"))
    }
}

#[tokio::test]
async fn the_database_is_created_once_with_its_credentials_kept_off_command_lines() {
    let tools = Tools::new("exit 0");
    assert!(tools.database().prepare().await.unwrap());
    let calls = tools.calls();
    let data = tools.layout.postgres();
    let staging = tools.layout.data().join("postgres.new");
    assert!(
        calls[0].starts_with(&format!(
            "initdb --pgdata {} --username=mash --auth=scram-sha-256 --encoding=UTF8 --locale-provider=builtin --builtin-locale=C.UTF-8 --locale=C --pwfile=",
            staging.display()
        )),
        "{}",
        calls[0]
    );
    assert_eq!(
        calls[1],
        format!(
            "postgres -D {} -c port=5999 -c listen_addresses=127.0.0.1 -c unix_socket_directories= -c shared_buffers=256MB -c shared_preload_libraries=pg_stat_statements,pg_prewarm -c pg_stat_statements.track=top -c pg_stat_statements.track_utility=off",
            staging.display()
        )
    );
    assert!(
        calls[2].starts_with(
            "psql --host=127.0.0.1 --port=5999 --no-psqlrc --quiet --set=ON_ERROR_STOP=1 --username=mash --dbname=postgres --file="
        ),
        "{}",
        calls[2]
    );
    // The passwords reach the tools through a private file and the
    // environment; a `PGDATA` of this user's own PostgreSQL does not.
    assert_eq!(calls[3], "psql env writer-secret reader-secret unset");
    assert_eq!(calls[4], "postgres stopped");
    assert!(!calls.iter().take(3).any(|call| call.contains("secret")));
    assert_eq!(
        std::fs::read_to_string(tools.root.path().join("password-read")).unwrap(),
        "writer-secret"
    );
    let schema = std::fs::read_to_string(tools.root.path().join("schema-read")).unwrap();
    assert!(schema.starts_with("CREATE DATABASE mash;"));
    assert!(schema.contains("CREATE ROLE mash_analytics_reader LOGIN PASSWORD :'reader_password'"));
    assert!(schema.contains("GRANT mash_analytics_reader TO mash WITH INHERIT TRUE, SET FALSE;"));
    assert!(!schema.contains("secret"));
    // Moved into place whole, with the build that made it recorded.
    assert_eq!(
        std::fs::read_to_string(data.join(database::BUILD_FILE)).unwrap(),
        "19.0.0\n"
    );
    assert!(!staging.exists());
    for left in ["initdb.password", "schema.sql"] {
        assert!(!tools.layout.root.join(left).exists(), "{left}");
    }
    // A second start finds it and runs nothing.
    assert!(!tools.database().prepare().await.unwrap());
    assert_eq!(tools.calls().len(), calls.len());
}

#[tokio::test]
async fn a_database_that_could_not_be_prepared_is_not_left_in_place() {
    let tools = Tools::new("exit 3");
    let error = tools.database().prepare().await.unwrap_err();
    assert!(
        error.error.message.contains("`psql` failed"),
        "{}",
        error.error.message
    );
    assert!(error.error.message.contains("prepare.log"));
    assert!(!tools.layout.postgres().exists());
    assert!(!database::existing(&tools.layout).unwrap());
    // The database it was run against was stopped.
    assert_eq!(tools.calls().last().unwrap(), "postgres stopped");
}

#[test]
fn a_database_from_another_major_version_is_refused_untouched() {
    // The native service ran PostgreSQL 17.12 before a release shipped.
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path());
    std::fs::create_dir_all(layout.postgres()).unwrap();
    std::fs::write(layout.postgres().join("PG_VERSION"), "19\n").unwrap();
    assert!(database::existing(&layout).unwrap());
    std::fs::write(layout.postgres().join(database::BUILD_FILE), "19.3.0\n").unwrap();
    assert!(database::existing(&layout).unwrap());
    std::fs::write(layout.postgres().join(database::BUILD_FILE), "17.12.0\n").unwrap();
    let message = database::existing(&layout).unwrap_err().error.message;
    assert!(
        message.contains("created by PostgreSQL 17.12.0, and this Mash runs PostgreSQL 19"),
        "{message}"
    );
    assert!(message.contains("`mash export DIRECTORY`"), "{message}");
    assert!(message.contains("`mash import DIRECTORY`"), "{message}");
    assert!(layout.postgres().join("PG_VERSION").exists());
}

// --- What the programs are given ------------------------------------------

pub(super) const SETTINGS_TEXT: &str = "MASH_RUNTIME=native\nMASH_POSTGRES_PASSWORD=writer-secret\nMASH_ANALYTICS_POSTGRES_PASSWORD=reader-secret\nMASH_QDRANT_KEY=search-secret\nMASH_NODE_TOKEN=machine-secret\nMASH_BIND_ADDRESS=127.0.0.1\nMASH_PORT=8787\nMASH_POSTGRES_PORT=5999\nMASH_QDRANT_PORT=6999\nMASH_QDRANT_GRPC_PORT=7999\n";

#[test]
fn the_programs_get_what_the_compose_file_gives_its_containers() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let plan = children::plan(
        &layout,
        SETTINGS_TEXT,
        Path::new("/opt/mash/mash-server"),
        None,
        &Search::Words,
        &[],
        "9.9.9",
    )
    .unwrap();
    assert_eq!(
        plan.ports,
        Ports {
            server: 8787,
            postgres: 5999,
            qdrant: 6999,
            qdrant_grpc: 7999,
            insights: None
        }
    );
    let order: Vec<Child> = plan.launches.iter().map(|launch| launch.child).collect();
    assert_eq!(order, THREE);
    let [postgres, qdrant, server] = &plan.launches[..] else {
        panic!("three programs");
    };
    let native = "/home/ada/.mash/service/native";
    assert_eq!(
        postgres.program,
        PathBuf::from(format!("{native}/programs/postgresql-19.0.0/bin/postgres"))
    );
    assert_eq!(postgres.environment, []);
    assert_eq!(postgres.without, ["PG"]);
    assert_eq!(postgres.stop, Signal::Interrupt);
    assert_eq!(
        qdrant.program,
        PathBuf::from(format!("{native}/programs/qdrant-1.20.0/qdrant"))
    );
    let variable = |launch: &Launch, name: &str| {
        launch
            .environment
            .iter()
            .find(|(variable, _)| variable == name)
            .map_or_else(|| panic!("{name} is not set"), |(_, value)| value.clone())
    };
    assert_eq!(variable(qdrant, "QDRANT__SERVICE__HOST"), "127.0.0.1");
    assert_eq!(variable(qdrant, "QDRANT__SERVICE__HTTP_PORT"), "6999");
    assert_eq!(variable(qdrant, "QDRANT__SERVICE__GRPC_PORT"), "7999");
    assert_eq!(
        variable(qdrant, "QDRANT__SERVICE__API_KEY"),
        "search-secret"
    );
    assert_eq!(variable(qdrant, "QDRANT__TELEMETRY_DISABLED"), "true");
    assert_eq!(
        variable(qdrant, "QDRANT__STORAGE__STORAGE_PATH"),
        format!("{native}/data/qdrant/storage")
    );
    assert_eq!(server.program, PathBuf::from("/opt/mash/mash-server"));
    assert_eq!(
        variable(server, "MASH_DATABASE_URL"),
        "postgresql://mash:writer-secret@127.0.0.1:5999/mash?sslmode=disable"
    );
    assert_eq!(
        variable(server, "MASH_ANALYTICS_DATABASE_URL"),
        "postgresql://mash_analytics_reader:reader-secret@127.0.0.1:5999/mash?sslmode=disable"
    );
    assert_eq!(variable(server, "MASH_QDRANT_URL"), "http://127.0.0.1:6999");
    assert_eq!(
        variable(server, "MASH_QDRANT_GRPC_URL"),
        "http://127.0.0.1:7999"
    );
    assert_eq!(variable(server, "MASH_QDRANT_KEY"), "search-secret");
    assert_eq!(variable(server, "MASH_NODE_TOKEN"), "machine-secret");
    // No Insights runtime in this service yet.
    assert!(
        !server
            .environment
            .iter()
            .any(|(name, _)| name == "MASH_INSIGHTS_URL")
    );
    // No credential is on a command line.
    for launch in &plan.launches {
        for argument in &launch.arguments {
            assert!(!argument.to_string_lossy().contains("secret"));
        }
    }
}

#[test]
fn the_server_configuration_is_the_compose_stacks_with_its_own_address_and_data() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let config: toml::Table =
        children::server_config(&layout, SETTINGS_TEXT, false, &Search::Words, None)
            .unwrap()
            .parse()
            .unwrap();
    assert_eq!(config["listen"].as_str(), Some("127.0.0.1:8787"));
    assert_eq!(
        config["data_dir"].as_str(),
        Some("/home/ada/.mash/service/native/data/server")
    );
    assert!(!config.contains_key("insights_url_env"));
    // The rest is the Compose stack's own server.toml.
    let mut compose: toml::Table = include_str!("../../../../deployment/compose/server.toml")
        .parse()
        .unwrap();
    let mut ours = config.clone();
    for key in ["listen", "data_dir", "insights_url_env"] {
        compose.remove(key);
        ours.remove(key);
    }
    assert_eq!(ours, compose);

    let missing = SETTINGS_TEXT.replace("MASH_QDRANT_PORT=6999\n", "");
    let error = children::plan(
        &layout,
        &missing,
        Path::new("x"),
        None,
        &Search::Words,
        &[],
        "1",
    )
    .err()
    .unwrap();
    assert!(error.error.message.contains("holds no MASH_QDRANT_PORT"));
    let named = SETTINGS_TEXT.replace("=127.0.0.1", "=localhost");
    let error = children::server_config(&layout, &named, false, &Search::Words, None).unwrap_err();
    assert!(error.error.message.contains("must be an IP address"));
}

// --- The owner ------------------------------------------------------------

pub(super) struct Service {
    pub(super) root: tempfile::TempDir,
    pub(super) layout: Layout,
}

impl Service {
    pub(super) fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout::new(root.path());
        layout.create().unwrap();
        Self { root, layout }
    }

    pub(super) fn calls(&self) -> Vec<String> {
        lines(&self.root.path().join("calls"))
    }

    /// A program that records its start and its stop, and runs until told.
    pub(super) fn steady(&self, child: Child) -> String {
        let calls = self.root.path().join("calls");
        format!(
            "echo 'start {name}' >> '{calls}'\ntrap 'echo \"stop {name}\" >> \"{calls}\"; exit 0' INT TERM\nwhile :; do sleep 0.02; done",
            name = child.name(),
            calls = calls.display()
        )
    }

    fn plan(&self, bodies: [String; 3]) -> Plan {
        self.plan_of(THREE.into_iter().zip(bodies).collect())
    }

    /// An owner's plan for stand-in programs with these bodies.
    pub(super) fn plan_of(&self, programs: Vec<(Child, String)>) -> Plan {
        let launches = programs
            .into_iter()
            .map(|(child, body)| {
                let program = self.root.path().join("bin").join(child.name());
                script(&program, &body);
                Launch {
                    child,
                    program,
                    arguments: Vec::new(),
                    once: Vec::new(),
                    environment: vec![("GIVEN".to_owned(), child.name().to_owned())],
                    without: &[],
                    directory: self.root.path().to_path_buf(),
                    // Nothing listens here, so nothing is taken for a leftover.
                    port: 1,
                    stop: if child == Child::Qdrant {
                        Signal::Terminate
                    } else {
                        Signal::Interrupt
                    },
                    grace: Duration::from_secs(10),
                }
            })
            .collect();
        Plan {
            layout: self.layout.clone(),
            version: "9.9.9".to_owned(),
            ports: Ports {
                server: 1,
                postgres: 1,
                qdrant: 1,
                qdrant_grpc: 1,
                insights: None,
            },
            launches,
        }
    }

    pub(super) fn phase(&self, child: Child) -> Option<Phase> {
        Some(State::read(&self.layout)?.child(child)?.phase)
    }
}

pub(super) const QUICK: Policy = Policy {
    first_delay: Duration::from_millis(20),
    longest_delay: Duration::from_millis(50),
    limit: 3,
    window: Duration::from_secs(60),
};

pub(super) type Running = (
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<Result<(), AppError>>,
);

pub(super) fn run(plan: Plan, policy: Policy) -> Running {
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(owner::run(plan, policy, async move {
        let _ = stopped.await;
    }));
    (stop, task)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_starts_in_order_records_its_state_and_stops_in_reverse() {
    let service = Service::new();
    let plan = service.plan(THREE.map(|child| service.steady(child)));
    let (stop, owner) = run(plan, QUICK);
    until("all three run", || {
        THREE
            .iter()
            .all(|child| service.phase(*child) == Some(Phase::Running))
    })
    .await;
    until("all three said so", || service.calls().len() == 3).await;
    assert_eq!(
        service.calls(),
        ["start postgres", "start qdrant", "start server"]
    );
    assert!(launch::running(&service.layout));
    let state = State::read(&service.layout).unwrap();
    assert_eq!(state.version, "9.9.9");
    assert_eq!(state.pid, std::process::id());
    assert_eq!(state.ports.postgres, 1);
    assert_eq!(state.failure(), None);
    for child in &state.children {
        assert!(crate::platform::daemon::alive(child.pid.unwrap()));
        assert_eq!((child.restarts, &child.last_error), (0, &None));
    }
    let mode = std::fs::metadata(service.layout.state())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // Each program's output goes to its own log.
    assert!(service.layout.log("postgres").exists());

    // A second owner for the same service is refused and disturbs nothing.
    let second = service.plan(THREE.map(|child| service.steady(child)));
    let error = owner::run(second, QUICK, std::future::pending())
        .await
        .unwrap_err();
    assert_eq!(error.error.kind, crate::ErrorKind::Conflict);
    assert!(error.error.message.contains("already running"));
    assert_eq!(service.calls().len(), 3);
    assert_eq!(State::read(&service.layout).unwrap(), state);

    stop.send(()).unwrap();
    owner.await.unwrap().unwrap();
    assert_eq!(
        service.calls()[3..],
        ["stop server", "stop qdrant", "stop postgres"]
    );
    let stopped = State::read(&service.layout).unwrap();
    for child in &stopped.children {
        assert_eq!((child.phase, child.pid), (Phase::Stopped, None));
    }
    for child in &state.children {
        assert!(!crate::platform::daemon::alive(child.pid.unwrap()));
    }
    assert!(!launch::running(&service.layout));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_exits_is_started_again_after_a_pause() {
    let service = Service::new();
    let counter = service.root.path().join("attempts");
    // Qdrant exits twice, then stays.
    let flaky = format!(
        "echo attempt >> '{counter}'\n[ \"$(wc -l < '{counter}')\" -lt 3 ] && exit 7\n{}",
        service.steady(Child::Qdrant),
        counter = counter.display()
    );
    let plan = service.plan([
        service.steady(Child::Postgres),
        flaky,
        service.steady(Child::Server),
    ]);
    let (stop, owner) = run(plan, Policy { limit: 5, ..QUICK });
    until("qdrant stays", || {
        State::read(&service.layout).is_some_and(|state| {
            let qdrant = state.child(Child::Qdrant).unwrap();
            qdrant.phase == Phase::Running && qdrant.restarts == 2
        })
    })
    .await;
    let state = State::read(&service.layout).unwrap();
    let qdrant = state.child(Child::Qdrant).unwrap();
    let error = qdrant.last_error.as_deref().unwrap();
    assert!(error.starts_with("exited (exit status: 7)"), "{error}");
    assert!(error.contains("qdrant.log"), "{error}");
    assert_eq!(lines(&counter).len(), 3);
    // The others were not touched, and the server started after the first
    // attempt, not after Qdrant was well.
    for child in [Child::Postgres, Child::Server] {
        let other = state.child(child).unwrap();
        assert_eq!((other.phase, other.restarts), (Phase::Running, 0));
    }
    // Recorded as running once spawned; each says so a moment later.
    until("each program said it started", || {
        service
            .calls()
            .iter()
            .filter(|call| call.starts_with("start "))
            .count()
            == 3
    })
    .await;
    stop.send(()).unwrap();
    owner.await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_keeps_exiting_is_given_up_on_and_the_rest_keep_running() {
    let service = Service::new();
    let attempts = service.root.path().join("attempts");
    let plan = service.plan([
        service.steady(Child::Postgres),
        service.steady(Child::Qdrant),
        format!("echo attempt >> '{}'\nexit 1", attempts.display()),
    ]);
    let (stop, owner) = run(plan, QUICK);
    until("the server is given up on", || {
        service.phase(Child::Server) == Some(Phase::Failed)
    })
    .await;
    let state = State::read(&service.layout).unwrap();
    let (child, error) = state.failure().unwrap();
    assert_eq!(child, Child::Server);
    assert!(
        error.contains("exited 3 times within 60 s, so it is not started again"),
        "{error}"
    );
    assert!(error.contains("server.log"), "{error}");
    let server = state.child(Child::Server).unwrap();
    assert_eq!((server.restarts, server.pid), (2, None));
    // No fourth attempt, however long the owner lives.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(lines(&attempts).len(), 3);
    for child in [Child::Postgres, Child::Qdrant] {
        assert_eq!(service.phase(child), Some(Phase::Running));
    }
    assert!(!owner.is_finished());
    stop.send(()).unwrap();
    owner.await.unwrap().unwrap();
    assert_eq!(
        service.calls()[2..],
        ["stop qdrant", "stop postgres"],
        "the programs still running stop in order"
    );
}

/// A server that refuses the history database (one from before Mash 0.5, or
/// from a newer Mash) is not started again, and what it said is recorded.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_refuses_the_history_database_is_not_started_again() {
    let service = Service::new();
    let attempts = service.root.path().join("attempts");
    let refusal = serde_json::to_string(&AppError::schema(
        "The history database was created by Mash 0.4 or earlier (schema 22) and was left unchanged.",
    ))
    .unwrap();
    let plan = service.plan([
        service.steady(Child::Postgres),
        service.steady(Child::Qdrant),
        format!(
            "echo attempt >> '{}'\necho '{refusal}' >&2\nexit 7",
            attempts.display()
        ),
    ]);
    let (stop, owner) = run(plan, QUICK);
    until("the server is given up on", || {
        service.phase(Child::Server) == Some(Phase::Failed)
    })
    .await;
    let state = State::read(&service.layout).unwrap();
    let (child, error) = state.failure().unwrap();
    assert_eq!(child, Child::Server);
    assert!(error.contains("refused the history database"), "{error}");
    assert!(error.contains("Mash 0.4 or earlier (schema 22)"), "{error}");
    assert!(error.contains("server.log"), "{error}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(lines(&attempts).len(), 1, "never started again");
    assert_eq!(state.child(Child::Server).unwrap().restarts, 0);
    stop.send(()).unwrap();
    owner.await.unwrap().unwrap();
}

/// An owner that was killed leaves its programs running. The next owner
/// stops a recorded one whose port still answers before starting its own.
#[tokio::test(flavor = "multi_thread")]
async fn programs_left_by_a_killed_owner_are_stopped_before_new_ones_start() {
    let service = Service::new();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut leftover = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let recorded = leftover.id();
    // Collected at once, as the system does for a program whose owner died.
    let ended = std::thread::spawn(move || leftover.wait().unwrap());
    let mut unrelated = std::process::Command::new("sleep")
        .arg("60")
        .spawn()
        .unwrap();
    let mut earlier = State::new(
        "9.9.8",
        service.plan(THREE.map(|_| String::new())).ports,
        &THREE,
    );
    earlier.children[1].pid = Some(recorded);
    // Recorded too, but nothing answers on its port: not taken for ours.
    earlier.children[2].pid = Some(unrelated.id());
    earlier.write(&service.layout).unwrap();
    let mut plan = service.plan(THREE.map(|child| service.steady(child)));
    plan.launches[1].port = port;
    let (stop, owner) = run(plan, QUICK);
    until("the new programs run", || {
        service.phase(Child::Server) == Some(Phase::Running)
    })
    .await;
    assert!(!ended.join().unwrap().success());
    assert!(unrelated.try_wait().unwrap().is_none());
    unrelated.kill().unwrap();
    unrelated.wait().unwrap();
    assert_eq!(State::read(&service.layout).unwrap().version, "9.9.9");
    stop.send(()).unwrap();
    owner.await.unwrap().unwrap();
}

// --- Registration with the user's service manager -------------------------

pub(super) fn host(directory: &Path) -> Host {
    Host {
        directory: directory.to_path_buf(),
        path: std::ffi::OsString::new(),
        tokens: directory.join("node.env"),
        first_port: || 8787,
        platform: Platform::LinuxX86_64,
        preferred: None,
        supervisor: false,
        service_name: None,
        owner_program: "/opt/mash/mash".into(),
        server_program: "/opt/mash/mash-server".into(),
        annotation: || None,
        insights: crate::test_support::ANSWERS,
    }
}

#[test]
fn the_service_name_comes_from_its_directory_or_the_environment() {
    let real = host(Path::new("/home/ada/.mash/service"));
    let throwaway = host(Path::new("/tmp/check/home/.mash/service"));
    let name = launch::name(&real, Supervisor::SystemdUser);
    assert!(name.starts_with("mash-service-") && name.ends_with(".service"));
    assert_eq!(name.len(), "mash-service-".len() + 8 + ".service".len());
    assert_eq!(name, launch::name(&real, Supervisor::SystemdUser));
    assert_ne!(name, launch::name(&throwaway, Supervisor::SystemdUser));
    assert!(launch::name(&real, Supervisor::LaunchAgent).starts_with("dev.mash.mash-service-"));
    let mut named = real;
    named.service_name = Some("mash-check".to_owned());
    assert_eq!(
        launch::name(&named, Supervisor::SystemdUser),
        "mash-check.service"
    );
    assert_eq!(
        launch::name(&named, Supervisor::LaunchAgent),
        "dev.mash.mash-check"
    );
}

#[test]
fn the_definitions_run_the_owner_and_let_it_stop_its_programs_itself() {
    let program = Path::new("/opt/mash 100%/mash");
    let directory = Path::new("/home/ada/.mash/service");
    let log = Path::new("/home/ada/.mash/service/native/logs/owner.log");
    let unit = launch::definition(
        Supervisor::SystemdUser,
        "mash-service-1a2b3c4d.service",
        program,
        directory,
        log,
    )
    .unwrap();
    assert!(
        unit.contains(
            "ExecStart=\"/opt/mash 100%%/mash\" __service-owner \"/home/ada/.mash/service\"\n"
        ),
        "{unit}"
    );
    for line in [
        "Restart=on-failure",
        // Only the owner is signalled: it stops the server, Qdrant and
        // PostgreSQL in that order, within the time allowed.
        "KillMode=mixed",
        "SendSIGKILL=no",
        "TimeoutStopSec=700",
        "WantedBy=default.target",
    ] {
        assert!(unit.lines().any(|found| found == line), "{line}\n{unit}");
    }
    let agent = launch::definition(
        Supervisor::LaunchAgent,
        "dev.mash.mash-service-1a2b3c4d",
        Path::new("/Applications/Mash & Co.app/Contents/MacOS/mash"),
        directory,
        log,
    )
    .unwrap();
    assert!(agent.contains("<key>Label</key><string>dev.mash.mash-service-1a2b3c4d</string>"));
    assert!(agent.contains(
        "<key>ProgramArguments</key><array><string>/Applications/Mash &amp; Co.app/Contents/MacOS/mash</string><string>__service-owner</string><string>/home/ada/.mash/service</string></array>"
    ), "{agent}");
    assert!(agent.contains(
        "<key>AssociatedBundleIdentifiers</key><array><string>io.getmash.desktop</string></array>"
    ));
    assert!(agent.contains("<key>ExitTimeOut</key><integer>700</integer>"));
    assert!(agent.contains(
        "<key>StandardErrorPath</key><string>/home/ada/.mash/service/native/logs/owner.log</string>"
    ));
    let error = launch::definition(
        Supervisor::SystemdUser,
        "x.service",
        Path::new("/opt/\"mash\"/mash"),
        directory,
        log,
    )
    .unwrap_err();
    assert!(error.error.message.contains("MASH_SERVICE_SUPERVISOR=none"));
}

// --- Stop and removal ------------------------------------------------------

/// With no owner running, stopping has nothing to wait for; removal for
/// `mash uninstall` takes the downloaded programs and leaves the history.
#[tokio::test(flavor = "multi_thread")]
async fn stopping_tells_the_owner_and_removal_keeps_the_history() {
    let root = tempfile::tempdir().unwrap();
    let host = host(&root.path().join("service"));
    let layout = Layout::new(&host.directory);
    layout.create().unwrap();
    std::fs::write(host.directory.join(crate::SETTINGS), SETTINGS_TEXT).unwrap();
    std::fs::create_dir_all(layout.postgres()).unwrap();
    std::fs::write(layout.postgres().join("PG_VERSION"), "19\n").unwrap();
    std::fs::create_dir_all(layout.programs().join("qdrant-1.20.0")).unwrap();
    // Nothing runs: stopping is done at once and changes nothing.
    stop(&host).await.unwrap();
    assert!(crate::history_kept(&host).contains("native/data"));
    assert_eq!(diagnosis(&host), None);
    remove(&host).await.unwrap();
    assert!(!layout.programs().exists());
    assert!(layout.postgres().join("PG_VERSION").exists());
    assert!(host.directory.join(crate::SETTINGS).exists());
    // Removing again finds nothing to do.
    remove(&host).await.unwrap();
}

#[test]
fn lingering_is_off_only_when_systemd_says_so() {
    assert!(launch::lingering_off("Linger=no\n"));
    assert!(!launch::lingering_off("Linger=yes\n"));
    // No answer is no note: Mash does not guess.
    assert!(!launch::lingering_off(""));
    assert!(launch::LINGERING.contains("stops when your last session ends"));
}

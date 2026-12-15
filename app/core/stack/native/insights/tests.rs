//! `mash insights install` with a stand-in `uv`, and the owner with the
//! runtime as its fourth program. The real `uv`, Python and packages are
//! exercised by `tools/native-service-check.sh`.
use super::super::children;
use super::super::search::Search;
use super::super::state::{Child, Phase, State};
use super::super::tests::{QUICK, SETTINGS_TEXT, Service, host, lines, run, script, until};
use super::*;
use crate::core::stack::files::prepare;
use crate::core::stack::insights as commands;
use crate::core::stack::{Runtime, tests::Fixture};
use std::collections::BTreeSet;

const VERSION: &str = env!("CARGO_PKG_VERSION");

// --- The package built into mash ------------------------------------------

fn tree(directory: &Path, root: &Path, found: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().unwrap() != "__pycache__" {
                tree(&path, root, found);
            }
        } else if path.extension().is_none_or(|extension| extension != "pyc") {
            let relative = path.strip_prefix(root).unwrap();
            let parts: Vec<_> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            found.insert(parts.join("/"));
        }
    }
}

/// A source file added to `insights/src` and not listed would be missing
/// from every runtime `mash insights install` builds.
#[test]
fn the_embedded_package_is_the_one_in_the_repository() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../insights");
    let mut expected = BTreeSet::from(["pyproject.toml".to_owned(), "uv.lock".to_owned()]);
    tree(&root.join("src"), &root, &mut expected);
    let listed: BTreeSet<String> = source::FILES
        .iter()
        .map(|(path, _)| (*path).to_owned())
        .collect();
    assert_eq!(
        listed, expected,
        "update insights/source.rs to match insights/"
    );
    assert_eq!(listed.len(), source::FILES.len(), "a file is listed twice");
    for (path, text) in source::FILES {
        assert_eq!(
            *text,
            std::fs::read_to_string(root.join(path)).unwrap(),
            "{path}"
        );
        assert!(
            !path.contains("tests/") && !path.starts_with("README"),
            "{path}"
        );
    }
    let written = tempfile::tempdir().unwrap();
    source::write(&written.path().join("source")).unwrap();
    let mut found = BTreeSet::new();
    tree(
        &written.path().join("source"),
        &written.path().join("source"),
        &mut found,
    );
    assert_eq!(found, expected);
}

// --- Installing -------------------------------------------------------------

/// A built `mash-insights` that answers the readiness check as the real one
/// does, from the answers in `ANSWERS` (the fixture's `answers` directory).
const WORKS: &str =
    "case $(cat) in *preview*) cat ANSWERS/preview.json;; *) cat ANSWERS/topics.json;; esac";

/// A service without containers that this release started, and a stand-in
/// `uv` where the pinned one is unpacked.
struct Installation {
    fixture: Fixture,
    layout: Layout,
}

impl Installation {
    /// `uv` runs `body` after recording its call. `built` is what the
    /// `mash-insights` it creates does; `ANSWERS` in it names the directory
    /// that holds the answers the real runtime gave the readiness check.
    async fn new(body: &str, built: &str) -> Self {
        let mut fixture = Fixture::new(&[], "none");
        fixture.host.platform = Platform::LinuxX86_64;
        prepare(&fixture.host, VERSION, Some(Runtime::Native))
            .await
            .unwrap();
        let layout = Layout::new(&fixture.host.directory);
        layout.create().unwrap();
        let root = fixture.root.path();
        let answers = root.join("answers");
        std::fs::create_dir_all(&answers).unwrap();
        for (name, text) in [
            ("preview.json", include_str!("readiness/preview.json")),
            ("topics.json", include_str!("readiness/topics.json")),
        ] {
            std::fs::write(answers.join(name), text).unwrap();
        }
        let built = built.replace("ANSWERS", &answers.display().to_string());
        let uv = layout.programs().join(Program::Uv.directory()).join("uv");
        script(
            &uv,
            &format!(
                "echo \"uv $*\" >> '{calls}'\nenv | sort > '{seen}'\npwd > '{cwd}'\n{body}\nmkdir -p \"$UV_PROJECT_ENVIRONMENT/bin\" \"$UV_PROJECT_ENVIRONMENT/lib/numpy/tests\" \"$UV_PYTHON_INSTALL_DIR\"\necho x > \"$UV_PROJECT_ENVIRONMENT/lib/numpy/tests/test_x.py\"\necho x > \"$UV_PROJECT_ENVIRONMENT/lib/numpy/core.py\"\necho x > \"$UV_PYTHON_INSTALL_DIR/python\"\nprintf '#!/bin/sh\\n{built}\\n' > \"$UV_PROJECT_ENVIRONMENT/bin/mash-insights\"\nchmod 755 \"$UV_PROJECT_ENVIRONMENT/bin/mash-insights\"",
                calls = root.join("calls").display(),
                seen = root.join("seen").display(),
                cwd = root.join("cwd").display(),
            ),
        );
        Self { fixture, layout }
    }

    fn environment(&self) -> PathBuf {
        self.layout.insights().join(format!("env-{VERSION}"))
    }

    fn source(&self) -> PathBuf {
        self.layout.insights().join(format!("source-{VERSION}"))
    }

    fn builds(&self) -> usize {
        self.fixture.calls().len()
    }
}

#[tokio::test]
async fn install_builds_the_environment_once_and_records_it() {
    let installation = Installation::new("", WORKS).await;
    let host = &installation.fixture.host;
    assert!(commands::installable(host) && commands::offered(host));
    assert_eq!(
        commands::note(host).map(|(_, warning)| warning),
        Some(false)
    );
    assert!(commands::note(host).unwrap().0.contains("is not installed"));
    let installed_now = commands::install(host).await.unwrap();
    assert_eq!(installed_now.outcome, Outcome::Installed);
    assert_eq!(installed_now.version, VERSION);
    assert_eq!(installed_now.directory, Some(installation.environment()));
    assert!(installed_now.environment_bytes > 0 && installed_now.python_bytes > 0);
    assert!(installed_now.uv_bytes > 0);
    // The service is not running: nothing to restart.
    assert!(!installed_now.restarted);
    assert_eq!(
        installation.fixture.calls(),
        ["uv sync --frozen --no-dev --no-editable --python 3.12"]
    );
    // `uv` ran in the package written out from this program.
    let source = installation.source();
    assert_eq!(
        std::fs::read_to_string(installation.fixture.root.path().join("cwd"))
            .unwrap()
            .trim(),
        source.canonicalize().unwrap().display().to_string()
    );
    assert!(source.join("pyproject.toml").is_file());
    assert!(source.join("src/mash/insights/server.py").is_file());
    // The packages' own test suites are not kept.
    let environment = installation.environment();
    assert!(environment.join("lib/numpy/core.py").exists());
    assert!(!environment.join("lib/numpy/tests").exists());
    let recorded: serde_json::Value = serde_json::from_slice(
        &std::fs::read(installation.layout.insights().join("installed.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(recorded["version"], VERSION);
    assert_eq!(recorded["uv"], "0.13.13");
    assert_eq!(recorded["python"], "3.12");
    assert_eq!(
        installed(&installation.layout).unwrap().program,
        environment.join("bin/mash-insights")
    );
    assert!(!commands::installable(host) && !commands::offered(host));
    assert_eq!(commands::note(host), None);

    // Again: nothing is built, nothing changes.
    let again = commands::install(host).await.unwrap();
    assert_eq!(again.outcome, Outcome::Current);
    assert_eq!(installation.builds(), 1);
}

/// Every `uv` setting is stated, and nothing of this user's Python or `uv`
/// environment reaches it.
#[tokio::test]
async fn uv_sees_only_the_settings_mash_gives_it() {
    let installation = Installation::new("", WORKS).await;
    commands::install(&installation.fixture.host).await.unwrap();
    let seen = lines(&installation.fixture.root.path().join("seen"));
    let value = |name: &str| {
        seen.iter()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            .map(str::to_owned)
    };
    let programs = installation.layout.programs();
    assert_eq!(
        value("UV_PROJECT_ENVIRONMENT"),
        Some(installation.environment().display().to_string())
    );
    assert_eq!(
        value("UV_PYTHON_INSTALL_DIR"),
        Some(programs.join("python").display().to_string())
    );
    for (name, expected) in [
        ("UV_PYTHON_PREFERENCE", "only-managed"),
        ("UV_PYTHON_DOWNLOADS", "automatic"),
        ("UV_PYTHON_INSTALL_BIN", "0"),
        ("UV_NO_CACHE", "1"),
        ("UV_NO_CONFIG", "1"),
        ("UV_LINK_MODE", "copy"),
        ("UV_COMPILE_BYTECODE", "1"),
        ("UV_NO_PROGRESS", "1"),
    ] {
        assert_eq!(value(name).as_deref(), Some(expected), "{name}");
    }
    // Whatever the environment these tests run in holds (a developer's
    // virtual environment, a `uv run`), only the ten settings above pass.
    let given: Vec<&String> = seen.iter().filter(|line| line.starts_with("UV_")).collect();
    assert_eq!(given.len(), 10, "{given:?}");
    for prefix in children::PYTHON_VARIABLES {
        if *prefix != "UV_" {
            assert!(
                !seen.iter().any(|line| line.starts_with(prefix)),
                "{prefix} reached uv"
            );
        }
    }
    assert_eq!(
        children::PYTHON_VARIABLES,
        ["PYTHON", "VIRTUAL_ENV", "PIP_", "UV_", "CONDA_"]
    );
}

#[tokio::test]
async fn a_runtime_that_does_not_run_or_is_from_another_release_is_built_again() {
    let installation = Installation::new("", WORKS).await;
    let host = &installation.fixture.host;
    commands::install(host).await.unwrap();
    // Its executable stopped working.
    script(
        &installation.environment().join("bin/mash-insights"),
        "exit 1",
    );
    let repaired = commands::install(host).await.unwrap();
    assert_eq!(repaired.outcome, Outcome::Repaired);
    assert_eq!(installation.builds(), 2);

    // An earlier release installed it: its environment, source and `uv`.
    let home = installation.layout.insights();
    let record = home.join("installed.json");
    let earlier = std::fs::read_to_string(&record)
        .unwrap()
        .replace(VERSION, "0.0.1");
    std::fs::write(&record, earlier).unwrap();
    for old in ["env-0.0.1/bin", "source-0.0.1"] {
        std::fs::create_dir_all(home.join(old)).unwrap();
    }
    script(&home.join("env-0.0.1/bin/mash-insights"), "exit 0");
    std::fs::create_dir_all(installation.layout.programs().join("uv-0.1.0")).unwrap();
    // Doctor has nothing to say: the next start rebuilds it.
    assert_eq!(commands::note(host), None);
    assert!(outdated(&installation.layout));
    let upgraded = commands::install(host).await.unwrap();
    assert_eq!(upgraded.outcome, Outcome::Upgraded);
    assert_eq!(installation.builds(), 3);
    assert!(!home.join("env-0.0.1").exists() && !home.join("source-0.0.1").exists());
    assert!(!installation.layout.programs().join("uv-0.1.0").exists());
    assert!(installation.environment().is_dir() && installation.source().is_dir());
    assert_eq!(commands::note(host), None);
}

#[tokio::test]
async fn a_failed_build_leaves_nothing_installed_and_says_what_uv_said() {
    let failing = Installation::new(
        "echo 'error: no wheel for numba' >&2; mkdir -p \"$UV_PROJECT_ENVIRONMENT/half\"; exit 2",
        WORKS,
    )
    .await;
    let host = &failing.fixture.host;
    let message = commands::install(host).await.unwrap_err().error.message;
    assert!(message.contains("was not installed"), "{message}");
    assert!(
        message.contains("It said: error: no wheel for numba"),
        "{message}"
    );
    assert!(message.contains("insights-install.log"), "{message}");
    assert!(
        message.contains("run `mash insights install` again"),
        "{message}"
    );
    assert!(!failing.environment().exists() && !failing.source().exists());
    assert!(installed(&failing.layout).is_none());
    assert!(commands::installable(host));

    // Built, and what was built does not start.
    let broken = Installation::new("", "echo \"No module named numpy\" >&2; exit 1").await;
    let message = commands::install(&broken.fixture.host)
        .await
        .unwrap_err()
        .error
        .message;
    assert!(
        message.contains("does not work, so it was removed"),
        "{message}"
    );
    assert!(
        message.contains(
            "a preview failed: the runtime exited with exit status: 1: No module named numpy"
        ),
        "{message}"
    );
    assert!(!broken.environment().exists() && !broken.source().exists());
    assert!(installed(&broken.layout).is_none());
}

/// Install `built`, which answers from the real runtime's answers as
/// `change` leaves them, and return why it was refused.
async fn refused(change: impl FnOnce(&Path)) -> String {
    let installation = Installation::new("", WORKS).await;
    change(&installation.fixture.root.path().join("answers"));
    let message = commands::install(&installation.fixture.host)
        .await
        .unwrap_err()
        .error
        .message;
    // Nothing that failed its check is left installed.
    assert!(!installation.environment().exists() && !installation.source().exists());
    assert!(installed(&installation.layout).is_none());
    assert!(
        message.contains("does not work, so it was removed"),
        "{message}"
    );
    message
}

/// Starting is not enough: the runtime answers a preview and a small theme
/// fit, and Mash reads both with the types it reads every answer with.
#[tokio::test]
async fn a_runtime_whose_answers_mash_cannot_read_is_not_installed() {
    // A field Mash's types require is missing from the theme fit.
    let message = refused(|answers| {
        let path = answers.join("topics.json");
        let text = std::fs::read_to_string(&path).unwrap();
        let mut answer: serde_json::Value = serde_json::from_str(&text).unwrap();
        answer["result"]
            .as_object_mut()
            .unwrap()
            .remove("provenance");
        std::fs::write(&path, answer.to_string()).unwrap();
    })
    .await;
    assert!(
        message.contains(
            "a theme fit failed: Mash cannot read its answer (missing field `provenance`)"
        ),
        "{message}"
    );

    // The runtime refuses what Mash sends it.
    let message = refused(|answers| {
        std::fs::write(
            answers.join("preview.json"),
            r#"{"ok":false,"error":{"code":"invalid_request","message":"Request does not match the analytical protocol."}}"#,
        )
        .unwrap();
    })
    .await;
    assert!(
        message.contains(
            "a preview failed: invalid_request: Request does not match the analytical protocol."
        ),
        "{message}"
    );

    // It answers another request than the one asked.
    let message = refused(|answers| {
        std::fs::copy(answers.join("preview.json"), answers.join("topics.json")).unwrap();
    })
    .await;
    assert!(
        message.contains("a theme fit failed: it answered a different request"),
        "{message}"
    );

    // What it wrote is not the protocol at all.
    let message = refused(|answers| {
        std::fs::write(answers.join("preview.json"), "Traceback").unwrap();
    })
    .await;
    assert!(
        message.contains("a preview failed: its answer is not the protocol's"),
        "{message}"
    );
}

/// The check is on made-up history the runtime is given exactly as Mash
/// sends any analysis.
#[tokio::test]
async fn the_readiness_check_sends_made_up_history_as_an_analysis() {
    let installation = Installation::new("", "cat > ANSWERS/sent.json; exit 1").await;
    commands::install(&installation.fixture.host)
        .await
        .unwrap_err();
    let sent: serde_json::Value = serde_json::from_slice(
        &std::fs::read(installation.fixture.root.path().join("answers/sent.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(sent["operation"], "analysis");
    assert_eq!(sent["request"]["action"], "preview");
    assert_eq!(sent["dataset"]["source_revision"], "readiness-check");
    assert!(sent["embedding_batch"].is_null());
    let chats = sent["dataset"]["chats"].as_array().unwrap();
    assert!(chats.iter().all(|chat| chat["source_id"] == "check"));
}

#[tokio::test]
async fn install_is_refused_where_it_cannot_work_and_changes_nothing_in_containers() {
    // No service yet.
    let none = Fixture::new(&[], "none");
    let message = commands::install(&none.host)
        .await
        .unwrap_err()
        .error
        .message;
    assert!(
        message.contains("Run `mash services start` or `mash init` first"),
        "{message}"
    );
    assert!(!none.host.directory.exists());
    assert_eq!(
        commands::uninstall(&none.host).await.unwrap().outcome,
        Outcome::NotInstalled
    );

    // A service in containers turns its runtime's container on and off
    // (`stack::insights::tests`), and installs nothing here.
    let containers = Fixture::new(&["docker"], "none");
    crate::core::stack::start(&containers.host).await.unwrap();
    for response in [
        commands::install(&containers.host).await.unwrap(),
        commands::uninstall(&containers.host).await.unwrap(),
    ] {
        assert_eq!(response.directory, None);
    }
    assert!(!containers.host.directory.join("native").exists());
    assert!(!commands::installable(&containers.host));
    assert_eq!(commands::note(&containers.host), None);

    // Systems the runtime has no build for.
    for (platform, said) in [
        (Platform::MacosX86_64, "macOS on Apple silicon only"),
        (Platform::Windows, "part of the Mash service in containers"),
    ] {
        let mut installation = Installation::new("", WORKS).await;
        installation.fixture.host.platform = platform;
        let error = commands::install(&installation.fixture.host)
            .await
            .unwrap_err();
        assert!(
            error.error.message.contains(said),
            "{}",
            error.error.message
        );
        assert_eq!(installation.builds(), 0);
    }
    // An Intel Mac is told the same with a container service set up.
    let mut intel = Fixture::new(&["docker"], "none");
    crate::core::stack::start(&intel.host).await.unwrap();
    intel.host.platform = Platform::MacosX86_64;
    let message = commands::install(&intel.host)
        .await
        .unwrap_err()
        .error
        .message;
    assert!(message.contains("macOS on Apple silicon only"), "{message}");

    // A service a newer Mash has not started yet.
    let earlier = Installation::new("", WORKS).await;
    std::fs::write(earlier.fixture.host.directory.join("VERSION"), "0.0.1\n").unwrap();
    let message = commands::install(&earlier.fixture.host)
        .await
        .unwrap_err()
        .error
        .message;
    assert!(
        message.contains("Run `mash services start` to bring it to this release"),
        "{message}"
    );
    assert_eq!(earlier.builds(), 0);
}

#[tokio::test]
async fn uninstall_removes_the_runtime_and_keeps_saved_reports() {
    let installation = Installation::new("", WORKS).await;
    let host = &installation.fixture.host;
    commands::install(host).await.unwrap();
    let reports = installation.layout.insights_data().join("reports/group");
    std::fs::create_dir_all(&reports).unwrap();
    std::fs::write(reports.join("report.json"), "{}").unwrap();
    let programs = installation.layout.programs();
    std::fs::create_dir_all(programs.join("qdrant-1.20.0")).unwrap();
    let removed = commands::uninstall(host).await.unwrap();
    assert_eq!(removed.outcome, Outcome::Removed);
    assert!(removed.environment_bytes > 0 && removed.python_bytes > 0 && removed.uv_bytes > 0);
    assert!(!removed.restarted);
    assert!(!installation.environment().exists() && !installation.source().exists());
    assert!(!programs.join("python").exists());
    assert!(!programs.join(Program::Uv.directory()).exists());
    assert!(installed(&installation.layout).is_none());
    // What the service runs and what people saved stay.
    assert!(programs.join("qdrant-1.20.0").exists());
    assert!(reports.join("report.json").exists());
    assert_eq!(
        commands::uninstall(host).await.unwrap().outcome,
        Outcome::NotInstalled
    );
    // The wizard asks once: an answer of no is remembered.
    assert!(commands::offered(host));
    commands::decline(host);
    assert!(!commands::offered(host) && commands::installable(host));
}

// --- The fourth program -----------------------------------------------------

const WITH_RUNTIME: &str = "MASH_INSIGHTS_PORT=8999\nMASH_INSIGHTS_TOKEN=runtime-secret\n";

#[test]
fn an_installed_runtime_is_started_before_the_server_and_shares_a_token_with_it() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let settings = format!("{SETTINGS_TEXT}{WITH_RUNTIME}");
    let program = Path::new("/home/ada/.mash/service/native/insights/env-1/bin/mash-insights");
    let plan = children::plan(
        &layout,
        &settings,
        Path::new("/opt/mash/mash-server"),
        Some(program),
        &Search::Words,
        &[],
        "9.9.9",
    )
    .unwrap();
    let order: Vec<Child> = plan.launches.iter().map(|launch| launch.child).collect();
    assert_eq!(order, Child::ORDER);
    assert_eq!(order[2..], [Child::Insights, Child::Server]);
    assert_eq!(plan.ports.insights, Some(8999));
    let (runtime, server) = (&plan.launches[2], &plan.launches[3]);
    assert_eq!(runtime.program, program);
    let arguments: Vec<_> = runtime
        .arguments
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        arguments,
        [
            "--serve",
            "127.0.0.1:8999",
            "--reports-root",
            "/home/ada/.mash/service/native/data/insights/reports"
        ]
    );
    let variable = |launch: &super::super::owner::Launch, name: &str| {
        launch
            .environment
            .iter()
            .find(|(variable, _)| variable == name)
            .map(|(_, value)| value.clone())
    };
    // The token goes to both through their environments, never an argument.
    assert_eq!(
        variable(runtime, "MASH_INSIGHTS_TOKEN").unwrap(),
        "runtime-secret"
    );
    assert_eq!(
        variable(server, "MASH_INSIGHTS_TOKEN").unwrap(),
        "runtime-secret"
    );
    assert_eq!(
        variable(server, "MASH_INSIGHTS_URL").unwrap(),
        "http://127.0.0.1:8999"
    );
    assert_eq!(
        variable(runtime, "NUMBA_CACHE_DIR").unwrap(),
        "/home/ada/.mash/service/native/data/insights/numba"
    );
    assert_eq!(variable(runtime, "OMP_NUM_THREADS").unwrap(), "2");
    assert_eq!(runtime.without, children::PYTHON_VARIABLES);
    let written = children::server_config(&layout, &settings, true, &Search::Words, None);
    let config: toml::Table = written.unwrap().parse().unwrap();
    assert_eq!(
        config["insights_url_env"].as_str(),
        Some("MASH_INSIGHTS_URL")
    );
    assert_eq!(
        config["insights_token_env"].as_str(),
        Some("MASH_INSIGHTS_TOKEN")
    );

    // Without one installed the service is the three programs it was.
    let without = children::plan(
        &layout,
        &settings,
        Path::new("x"),
        None,
        &Search::Words,
        &[],
        "1",
    )
    .unwrap();
    assert_eq!(without.launches.len(), 3);
    assert_eq!(without.ports.insights, None);
    assert!(
        !without.launches[2]
            .environment
            .iter()
            .any(|(name, _)| name.starts_with("MASH_INSIGHTS"))
    );
    // Installed into a service whose settings predate the runtime.
    let error = children::plan(
        &layout,
        SETTINGS_TEXT,
        Path::new("x"),
        Some(program),
        &Search::Words,
        &[],
        "1",
    )
    .err()
    .unwrap();
    assert!(error.error.message.contains("holds no MASH_INSIGHTS_PORT"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_runs_the_runtime_as_its_fourth_program_and_stops_it_after_the_server() {
    let service = Service::new();
    let attempts = service.root.path().join("attempts");
    // The runtime exits once, and is started again like any other program.
    let runtime = format!(
        "echo attempt >> '{attempts}'\n[ \"$(wc -l < '{attempts}')\" -lt 2 ] && exit 3\n{}",
        service.steady(Child::Insights),
        attempts = attempts.display()
    );
    let programs = Child::ORDER
        .into_iter()
        .map(|child| {
            let body = if child == Child::Insights {
                runtime.clone()
            } else {
                service.steady(child)
            };
            (child, body)
        })
        .collect();
    let (stop, owner) = run(service.plan_of(programs), QUICK);
    until("all four run", || {
        Child::ORDER
            .iter()
            .all(|child| service.phase(*child) == Some(Phase::Running))
    })
    .await;
    until("each said it started", || service.calls().len() == 4).await;
    let state = State::read(&service.layout).unwrap();
    let names: Vec<Child> = state.children.iter().map(|child| child.child).collect();
    assert_eq!(names, Child::ORDER);
    assert_eq!(state.child(Child::Insights).unwrap().restarts, 1);
    assert_eq!(state.child(Child::Server).unwrap().restarts, 0);
    assert!(service.layout.log("insights").exists());
    stop.send(()).unwrap();
    owner.await.unwrap().unwrap();
    // The server, the runtime's only caller, stops first.
    assert_eq!(
        service.calls()[4..],
        [
            "stop server",
            "stop insights",
            "stop qdrant",
            "stop postgres"
        ]
    );
}

#[test]
fn removal_for_mash_uninstall_takes_everything_but_the_saved_reports() {
    let root = tempfile::tempdir().unwrap();
    let host = host(&root.path().join("service"));
    let layout = Layout::new(&host.directory);
    layout.create().unwrap();
    for directory in [
        layout.insights().join("env-1/bin"),
        layout.insights().join("source-1"),
        layout.programs().join("python"),
        layout.programs().join("uv-0.13.13"),
        layout.programs().join("postgresql-19.0.0"),
        layout.insights_data().join("reports"),
    ] {
        std::fs::create_dir_all(directory).unwrap();
    }
    remove_files(&layout);
    assert!(!layout.insights().exists());
    assert!(!layout.programs().join("python").exists());
    assert!(!layout.programs().join("uv-0.13.13").exists());
    assert!(layout.programs().join("postgresql-19.0.0").exists());
    assert!(layout.insights_data().join("reports").exists());
}

/// A start is the upgrade of the whole service, the runtime included.
#[tokio::test]
async fn a_start_rebuilds_the_runtime_an_earlier_release_installed() {
    let installation = Installation::new("", WORKS).await;
    let host = &installation.fixture.host;
    let layout = &installation.layout;
    commands::install(host).await.unwrap();
    assert!(!outdated(layout));
    let home = layout.insights();
    let record = home.join("installed.json");
    let earlier = std::fs::read_to_string(&record)
        .unwrap()
        .replace(VERSION, "0.0.1");
    std::fs::write(&record, &earlier).unwrap();
    std::fs::create_dir_all(home.join("env-0.0.1/bin")).unwrap();
    script(&home.join("env-0.0.1/bin/mash-insights"), "exit 0");
    assert!(outdated(layout));
    let mut said = Vec::new();
    rebuild(host, layout, &mut |what| said.push(what))
        .await
        .unwrap();
    // `uv` was there already, so nothing was downloaded.
    assert_eq!(said, Vec::<String>::new());
    assert_eq!(installation.builds(), 2);
    assert!(!outdated(layout));
    assert_eq!(
        installed(layout).unwrap().program,
        installation.environment().join("bin/mash-insights")
    );
    assert!(!home.join("env-0.0.1").exists());
    assert_eq!(commands::note(host), None);
}

/// Another build of this release can carry a different package, so a
/// runtime built from one, or recorded before the package was, is rebuilt.
#[tokio::test]
async fn a_runtime_built_from_another_package_of_this_release_is_built_again() {
    let installation = Installation::new("", WORKS).await;
    let host = &installation.fixture.host;
    let layout = &installation.layout;
    commands::install(host).await.unwrap();
    let record = layout.insights().join("installed.json");
    let mut recorded: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
    assert_eq!(recorded["package"], source::digest());
    assert!(!outdated(layout));
    for package in [Some("another"), None] {
        match package {
            Some(digest) => recorded["package"] = digest.into(),
            None => drop(recorded.as_object_mut().unwrap().remove("package")),
        }
        std::fs::write(&record, recorded.to_string()).unwrap();
        assert!(outdated(layout), "{package:?}");
        let repaired = commands::install(host).await.unwrap();
        assert_eq!(repaired.outcome, Outcome::Repaired);
        assert!(!outdated(layout));
        recorded = serde_json::from_slice(&std::fs::read(&record).unwrap()).unwrap();
    }
    assert_eq!(installation.builds(), 3);
}

/// When the rebuild fails the service starts without the runtime, and
/// `mash doctor` says why until it is installed again.
#[tokio::test]
async fn a_failed_rebuild_leaves_no_runtime_and_a_reason() {
    let installation = Installation::new("", WORKS).await;
    let host = &installation.fixture.host;
    let layout = &installation.layout;
    commands::install(host).await.unwrap();
    let record = layout.insights().join("installed.json");
    let earlier = std::fs::read_to_string(&record)
        .unwrap()
        .replace(VERSION, "0.0.1");
    std::fs::write(
        &record,
        earlier.replace(&format!("env-{VERSION}"), "env-0.0.1"),
    )
    .unwrap();
    std::fs::rename(
        installation.environment(),
        layout.insights().join("env-0.0.1"),
    )
    .unwrap();
    assert!(outdated(layout));
    let uv = layout.programs().join(Program::Uv.directory()).join("uv");
    let working = std::fs::read_to_string(&uv).unwrap();
    script(&uv, "echo 'error: network unreachable' >&2; exit 2");
    let error = rebuild(host, layout, &mut |_| {}).await.unwrap_err();
    assert!(error.error.message.contains("network unreachable"));
    // Not recorded, so the owner that starts next runs three programs.
    assert!(installed(layout).is_none() && !outdated(layout));
    let (note, warning) = commands::note(host).unwrap();
    assert!(warning);
    assert!(
        note.contains("could not be rebuilt for this Mash release"),
        "{note}"
    );
    assert!(commands::installable(host));
    // Installing it again is the repair, and ends the note.
    std::fs::write(&uv, working).unwrap();
    assert_eq!(
        commands::install(host).await.unwrap().outcome,
        Outcome::Installed
    );
    assert_eq!(commands::note(host), None);
    assert!(!layout.insights().join("env-0.0.1").exists());
}

/// A running service restarts when the runtime it should run changed: added,
/// removed or rebuilt in place.
#[test]
fn a_rebuilt_runtime_restarts_a_running_service() {
    // wanted, runs, rebuilt
    assert!(!restart_needed(true, true, false));
    assert!(restart_needed(true, true, true));
    assert!(restart_needed(true, false, false));
    assert!(restart_needed(false, true, false));
    assert!(!restart_needed(false, false, true));
}

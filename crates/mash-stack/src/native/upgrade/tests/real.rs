//! The upgrade run for real, from `PostgreSQL` 18 to the pinned 19, on a
//! database the service's own migrations made. Ignored by default: it
//! downloads both builds (about 210 MB) unless `MASH_TEST_POSTGRES_PROGRAMS`
//! names a directory that already holds them, and keeps them there.
//!
//! `MASH_TEST_POSTGRES_PROGRAMS=DIR cargo test -p mash-app --lib
//! upgrade::tests::real -- --ignored`
use super::super::super::cluster::{Purpose, Tools, psql_arguments};
use super::super::super::database::{self, BUILD_FILE, Found, SCHEMA};
use super::super::super::install::Source;
use super::super::super::layout::Layout;
use super::super::super::release::{Asset, Program};
use super::super::record::{self, Step, Upgrade};
use super::super::{Hooks, Job};
use crate::core::stack::selection::Platform;
use std::path::{Path, PathBuf};

const EARLIER: &str = "18.7.0";
const LATER: &str = "19.0.0";
const PASSWORD: &str = "writer-secret";

/// `PostgreSQL` 18.7.0 for Linux on x86-64 from the publisher of the pinned
/// 19.0.0, size and digest from GitHub's release API on 2026-12-10.
fn earlier_source() -> Source {
    Source {
        program: Program::Postgres,
        base: format!(
            "https://github.com/theseus-rs/postgresql-binaries/releases/download/{EARLIER}"
        ),
        asset: Asset {
            name: "postgresql-18.7.0-x86_64-unknown-linux-musl.tar.gz",
            size: 103_481_839,
            sha256: "d1aa6f1a7bd9b746897562e73e99c0e66a099038faeda69d60c3cb00c157faa1",
        },
    }
}

/// Both builds, unpacked under `cache` as `postgresql-VERSION`.
async fn builds(cache: &Path) {
    std::fs::create_dir_all(cache).unwrap();
    for (source, build) in [
        (earlier_source(), EARLIER),
        (
            Source::of(Program::Postgres, Platform::LinuxX86_64).unwrap(),
            LATER,
        ),
    ] {
        let target = cache.join(format!("postgresql-{build}"));
        if target.join("bin/pg_upgrade").is_file() {
            continue;
        }
        // Each is unpacked into the pinned build's directory name first.
        let staging = tempfile::tempdir_in(cache).unwrap();
        source.install(staging.path(), &mut |_| {}).await.unwrap();
        std::fs::rename(staging.path().join(Program::Postgres.directory()), &target).unwrap();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn url(port: u16) -> String {
    format!("postgres://mash:{PASSWORD}@127.0.0.1:{port}/mash")
}

/// A service whose database PostgreSQL 18 created as the service does,
/// migrated by the Mash server's own migrations and holding two chats and
/// three messages.
struct Service {
    _root: tempfile::TempDir,
    layout: Layout,
    port: u16,
}

impl Service {
    async fn new(cache: &Path) -> Self {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout::new(root.path());
        layout.create().unwrap();
        for build in [EARLIER, LATER] {
            let name = format!("postgresql-{build}");
            std::os::unix::fs::symlink(cache.join(&name), layout.programs().join(&name)).unwrap();
        }
        let port = free_port();
        let program = layout.programs().join(format!("postgresql-{EARLIER}"));
        let log = layout.log("test");
        let tools = Tools {
            program: &program,
            log: &log,
            purpose: Purpose::Prepare,
        };
        let data = layout.postgres();
        database::initdb(&tools, &layout.root, &data, PASSWORD, &[])
            .await
            .unwrap();
        let server = tools.serve(&data, port).await.unwrap();
        let environment = [
            ("PGPASSWORD", PASSWORD),
            ("MASH_ANALYTICS_POSTGRES_PASSWORD", "reader-secret"),
        ];
        database::script(&tools, &layout.root, port, SCHEMA, &environment)
            .await
            .unwrap();
        let store = mash_history::history::HistoryStore::open(&url(port))
            .await
            .unwrap();
        drop(store);
        let writer = mash_history::history::schema_version();
        let rows = format!(
            "SELECT set_config('mash.writer_schema', '{writer}', false);
             INSERT INTO mash.machines (group_id, node_id, instance, record_owner) VALUES ('g', 'n', 'i', 'o');
             INSERT INTO mash.chats (group_id, node_id, id, provider) VALUES ('g', 'n', 'c1', 'codex'), ('g', 'n', 'c2', 'claude-code');
             INSERT INTO mash.messages (group_id, node_id, id, chat_id, ordinal, role, dialogue_characters, has_dialogue, projection_present)
                 VALUES ('g', 'n', 'm1', 'c1', 0, 'user', 5, true, false), ('g', 'n', 'm2', 'c1', 1, 'assistant', 7, true, false), ('g', 'n', 'm3', 'c2', 0, 'user', 3, true, false);"
        );
        let command = format!("--command={rows}");
        let arguments = psql_arguments(port, "mash", &[&command]);
        tools
            .run(
                "psql",
                &arguments,
                &environment[..1],
                super::super::super::cluster::TOOL,
            )
            .await
            .unwrap();
        server.stop().await.unwrap();
        std::fs::write(data.join(BUILD_FILE), format!("{EARLIER}\n")).unwrap();
        Self {
            _root: root,
            layout,
            port,
        }
    }

    fn job(&self, hooks: Hooks) -> Job<'_> {
        Job {
            layout: &self.layout,
            program: self.layout.programs().join(format!("postgresql-{LATER}")),
            build: LATER,
            port: self.port,
            password: PASSWORD,
            reader_password: "reader-secret",
            hooks,
        }
    }

    async fn run(&self, hooks: Hooks) -> Result<Option<Upgrade>, crate::AppError> {
        self.job(hooks)
            .run(&mut |what| eprintln!("upgrade: {what}"))
            .await
    }

    /// Finish as the start does, and read the upgraded database through the
    /// Mash server's own store.
    async fn finish(&self, upgrade: &Upgrade) -> record::Receipt {
        assert_eq!(upgrade.step, Step::Verified);
        let program = self.layout.programs().join(format!("postgresql-{LATER}"));
        let log = self.layout.log("test");
        let tools = Tools {
            program: &program,
            log: &log,
            purpose: Purpose::Prepare,
        };
        let server = tools
            .serve(&self.layout.postgres(), self.port)
            .await
            .unwrap();
        let store = mash_history::history::HistoryStore::open(&url(self.port))
            .await
            .unwrap();
        store.ping().await.unwrap();
        drop(store);
        server.stop().await.unwrap();
        let receipt = upgrade.finish(&self.layout, true).unwrap();
        assert!(!record::pending(&self.layout));
        assert_eq!((receipt.contents.chats, receipt.contents.messages), (2, 3));
        assert_eq!(
            receipt.contents.schema,
            mash_history::history::schema_version()
        );
        assert!(receipt.backup.is_file());
        assert!(receipt.backup_bytes > 0);
        assert!(
            receipt
                .backup
                .parent()
                .unwrap()
                .join("receipt.json")
                .is_file()
        );
        // The upgraded database is in place; the earlier one is kept aside,
        // its control file renamed by `pg_upgrade` and the directory marked.
        assert_eq!(database::found(&self.layout.postgres(), 19), Found::Current);
        assert!(!receipt.kept.join("global/pg_control").exists());
        assert!(matches!(
            database::found(&receipt.kept, 19),
            Found::Kept { .. }
        ));
        receipt
    }
}

fn cache() -> (Option<tempfile::TempDir>, PathBuf) {
    if let Some(directory) = std::env::var_os("MASH_TEST_POSTGRES_PROGRAMS") {
        (None, PathBuf::from(directory))
    } else {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().to_path_buf();
        (Some(directory), path)
    }
}

#[tokio::test]
#[ignore = "downloads PostgreSQL 18 and 19 and runs them; see the module's note"]
async fn postgres_18_is_upgraded_to_19_in_place_and_survives_interruptions() {
    if Platform::host() != Platform::LinuxX86_64 {
        eprintln!("only Linux on x86-64 has the earlier build pinned here");
        return;
    }
    let (_owned, cache) = cache();
    builds(&cache).await;

    // The upgrade itself, then a rerun that finds nothing to do.
    let service = Service::new(&cache).await;
    let upgrade = service.run(Hooks::default()).await.unwrap().unwrap();
    let receipt = service.finish(&upgrade).await;
    assert!(service.run(Hooks::default()).await.unwrap().is_none());
    assert!(database::existing(&service.layout).unwrap());
    // The earlier database put back in place is refused, untouched.
    std::fs::rename(
        service.layout.postgres(),
        service.layout.data().join("upgraded"),
    )
    .unwrap();
    std::fs::rename(&receipt.kept, service.layout.postgres()).unwrap();
    let message = database::existing(&service.layout)
        .unwrap_err()
        .error
        .message;
    assert!(message.contains("must never be started again"), "{message}");
    let refused = service.run(Hooks::default()).await.unwrap();
    assert!(
        refused.is_none(),
        "an upgrade is never begun on a kept database"
    );

    // Too little room: refused before anything is written.
    let service = Service::new(&cache).await;
    let message = service
        .run(Hooks {
            available: Some(10_000_000),
            interrupt: None,
        })
        .await
        .unwrap_err()
        .error
        .message;
    assert!(message.contains("MB are free"), "{message}");
    assert!(!record::pending(&service.layout));
    assert!(service.layout.postgres().join("global/pg_control").exists());

    // Stopped after `pg_upgrade --link` but before the exchange: the
    // earlier database is put back and the upgrade done again, with the
    // backup it already made.
    let service = Service::new(&cache).await;
    let stopped = service
        .run(Hooks {
            available: None,
            interrupt: Some(Step::Linking),
        })
        .await;
    assert!(stopped.is_err());
    let state = Upgrade::read(&service.layout).unwrap().unwrap();
    assert_eq!(state.step, Step::Linking);
    assert!(
        service
            .layout
            .postgres()
            .join("global/pg_control.old")
            .exists()
    );
    let backup = std::fs::metadata(state.backup(&service.layout)).unwrap();
    let upgrade = service.run(Hooks::default()).await.unwrap().unwrap();
    assert_eq!(upgrade.began, state.began);
    assert_eq!(
        std::fs::metadata(upgrade.backup(&service.layout))
            .unwrap()
            .modified()
            .unwrap(),
        backup.modified().unwrap(),
        "the matching backup is used again"
    );
    service.finish(&upgrade).await;

    // Stopped right after the exchange: it only goes forward.
    let service = Service::new(&cache).await;
    let stopped = service
        .run(Hooks {
            available: None,
            interrupt: Some(Step::Switched),
        })
        .await;
    assert!(stopped.is_err());
    assert_eq!(
        Upgrade::read(&service.layout).unwrap().unwrap().step,
        Step::Switched
    );
    assert_eq!(
        database::found(&service.layout.postgres(), 19),
        Found::Current
    );
    let upgrade = service.run(Hooks::default()).await.unwrap().unwrap();
    service.finish(&upgrade).await;
}

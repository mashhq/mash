use super::super::database::{self, BUILD_FILE, Found, KEPT_FILE};
use super::super::layout::Layout;
use super::super::tests::{lines, script};
use super::record::{self, Contents, Step, Upgrade};
use super::{Hooks, Job, steps};
use std::path::Path;

mod real;

fn data_directory(path: &Path, major: &str, build: Option<&str>) {
    std::fs::create_dir_all(path.join("global")).unwrap();
    std::fs::write(path.join("PG_VERSION"), format!("{major}\n")).unwrap();
    std::fs::write(path.join("global/pg_control"), "control").unwrap();
    if let Some(build) = build {
        std::fs::write(path.join(BUILD_FILE), format!("{build}\n")).unwrap();
    }
}

fn upgrade(step: Step) -> Upgrade {
    Upgrade {
        from: "18.7.0".to_owned(),
        to: "19.0.0".to_owned(),
        began: "20261210T120000Z".to_owned(),
        step,
        before: Some(Contents {
            schema: 26,
            chats: 2,
            messages: 5,
            records: 0,
        }),
        database_bytes: Some(9_000_000),
        backup_bytes: Some(1_000_000),
        process: None,
    }
}

#[test]
fn a_data_directory_is_told_apart_by_its_major_version_and_what_an_upgrade_left() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("postgres");
    assert_eq!(database::found(&directory, 19), Found::Missing);
    data_directory(&directory, "19", Some("19.0.0"));
    assert_eq!(database::found(&directory, 19), Found::Current);
    std::fs::write(directory.join(BUILD_FILE), "18.7.0\n").unwrap();
    assert_eq!(
        database::found(&directory, 19),
        Found::Earlier {
            major: 18,
            build: "18.7.0".to_owned()
        }
    );
    std::fs::write(directory.join(BUILD_FILE), "20.1.0\n").unwrap();
    assert_eq!(
        database::found(&directory, 19),
        Found::Other {
            build: "20.1.0".to_owned()
        }
    );
    // `pg_upgrade --link` renames the earlier database's control file.
    std::fs::write(directory.join(BUILD_FILE), "18.7.0\n").unwrap();
    std::fs::rename(
        directory.join("global/pg_control"),
        directory.join("global/pg_control.old"),
    )
    .unwrap();
    let kept = database::found(&directory, 19);
    assert_eq!(
        kept,
        Found::Kept {
            build: "18.7.0".to_owned()
        }
    );
    let message = database::refusal(&directory, &kept).error.message;
    assert!(message.contains("must never be started again"), "{message}");
    // Marked, it is refused even with its control file back.
    std::fs::rename(
        directory.join("global/pg_control.old"),
        directory.join("global/pg_control"),
    )
    .unwrap();
    std::fs::write(directory.join(KEPT_FILE), "kept\n").unwrap();
    assert!(matches!(
        database::found(&directory, 19),
        Found::Kept { .. }
    ));
}

#[test]
fn a_kept_database_put_back_in_place_is_refused_untouched() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path());
    data_directory(&layout.postgres(), "18", Some("18.7.0"));
    std::fs::write(layout.postgres().join(KEPT_FILE), "kept\n").unwrap();
    let message = database::existing(&layout).unwrap_err().error.message;
    assert!(message.contains("an upgrade kept"), "{message}");
    assert!(layout.postgres().join("global/pg_control").exists());
}

#[test]
fn too_little_room_is_refused_with_the_numbers() {
    let place = Path::new("/home/ada/.mash/service/native");
    steps::room(2_000_000_000, 1_000_000_000, place).unwrap();
    let message = steps::room(600_000_000, 1_000_000_000, place)
        .unwrap_err()
        .error
        .message;
    assert!(
        message.contains("needs about 1537 MB free in /home/ada/.mash/service/native"),
        "{message}"
    );
    assert!(
        message.contains("up to 1000 MB for the backup"),
        "{message}"
    );
    assert!(message.contains("600 MB are free"), "{message}");
    assert!(message.contains("Nothing was changed"), "{message}");
}

#[test]
fn the_state_file_is_read_back_and_an_unreadable_one_stops_the_start() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path());
    std::fs::create_dir_all(&layout.root).unwrap();
    assert!(Upgrade::read(&layout).unwrap().is_none());
    assert!(!record::pending(&layout));
    let mut written = upgrade(Step::BackedUp);
    written.reach(&layout, Step::Linking).unwrap();
    assert!(record::pending(&layout));
    assert_eq!(Upgrade::read(&layout).unwrap().unwrap(), written);
    let text = std::fs::read_to_string(record::state_file(&layout)).unwrap();
    assert!(text.contains("\"step\": \"linking\""), "{text}");
    std::fs::write(record::state_file(&layout), "{").unwrap();
    let message = Upgrade::read(&layout).unwrap_err().error.message;
    assert!(message.contains("cannot be read"), "{message}");
}

#[test]
fn an_interrupted_exchange_of_the_directories_is_finished_by_running_it_again() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path());
    let state = upgrade(Step::Switching);
    data_directory(&layout.postgres(), "18", Some("18.7.0"));
    data_directory(&record::staging(&layout), "19", None);
    // Stopped after the earlier directory was moved aside.
    let kept = state.kept(&layout);
    assert!(kept.ends_with("data/postgres.old-18-20261210T120000Z"));
    std::fs::rename(layout.postgres(), &kept).unwrap();
    steps::switch(&layout, &state).unwrap();
    assert_eq!(
        database::found(&layout.postgres(), 19),
        Found::Current,
        "the upgraded database is in place with its build recorded"
    );
    assert_eq!(
        std::fs::read_to_string(layout.postgres().join(BUILD_FILE)).unwrap(),
        "19.0.0\n"
    );
    assert!(!record::staging(&layout).exists());
    // Once done, running it again changes nothing.
    steps::switch(&layout, &state).unwrap();
    assert_eq!(database::found(&layout.postgres(), 19), Found::Current);

    // From the start, the earlier directory is marked as it is moved.
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path());
    data_directory(&layout.postgres(), "18", Some("18.7.0"));
    data_directory(&record::staging(&layout), "19", None);
    steps::switch(&layout, &state).unwrap();
    let note = std::fs::read_to_string(state.kept(&layout).join(KEPT_FILE)).unwrap();
    assert!(note.contains("must never be started again"), "{note}");
    assert!(matches!(
        database::found(&state.kept(&layout), 19),
        Found::Kept { .. }
    ));
}

#[test]
fn before_the_exchange_the_earlier_database_is_put_back_as_it_was() {
    let root = tempfile::tempdir().unwrap();
    let layout = Layout::new(root.path());
    data_directory(&layout.postgres(), "18", Some("18.7.0"));
    let global = layout.postgres().join("global");
    std::fs::rename(global.join("pg_control"), global.join("pg_control.old")).unwrap();
    data_directory(&record::staging(&layout), "19", None);
    std::fs::create_dir_all(record::work(&layout)).unwrap();
    steps::put_back(&layout).unwrap();
    assert!(global.join("pg_control").exists());
    assert!(!global.join("pg_control.old").exists());
    assert!(!record::staging(&layout).exists());
    assert!(!record::work(&layout).exists());
    assert_eq!(
        database::found(&layout.postgres(), 19),
        Found::Earlier {
            major: 18,
            build: "18.7.0".to_owned()
        }
    );
}

#[test]
fn the_earlier_build_is_found_by_its_version_or_its_major() {
    let root = tempfile::tempdir().unwrap();
    let programs = root.path();
    assert!(steps::earlier_program(programs, "18.7.0").is_none());
    for tool in ["postgres", "pg_ctl", "pg_controldata"] {
        script(&programs.join("postgresql-18.6.0/bin").join(tool), "exit 0");
    }
    assert_eq!(
        steps::earlier_program(programs, "18.7.0").unwrap(),
        programs.join("postgresql-18.6.0")
    );
    for tool in ["postgres", "pg_ctl", "pg_controldata"] {
        script(&programs.join("postgresql-18.7.0/bin").join(tool), "exit 0");
    }
    assert_eq!(
        steps::earlier_program(programs, "18.7.0").unwrap(),
        programs.join("postgresql-18.7.0")
    );
}

/// A service whose database an earlier major wrote, with stand-ins for both
/// builds' tools: the server runs until interrupted, and `psql` answers
/// what a history of two chats and five messages holds.
struct Earlier {
    root: tempfile::TempDir,
    layout: Layout,
}

impl Earlier {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let layout = Layout::new(root.path());
        layout.create().unwrap();
        data_directory(&layout.postgres(), "18", Some("18.7.0"));
        let calls = root.path().join("calls");
        for build in ["18.7.0", "19.0.0"] {
            let bin = layout.programs().join(format!("postgresql-{build}/bin"));
            let record =
                |name: &str| format!("echo \"{build} {name} $*\" >> '{}'", calls.display());
            script(
                &bin.join("postgres"),
                &format!(
                    "{}\ntrap 'echo \"{build} postgres stopped\" >> \"{}\"; exit 0' INT\nwhile :; do sleep 0.02; done",
                    record("postgres"),
                    calls.display()
                ),
            );
            script(&bin.join("pg_isready"), "exit 0");
            for tool in [
                "pg_ctl",
                "pg_controldata",
                "pg_dump",
                "pg_upgrade",
                "initdb",
                "vacuumdb",
            ] {
                script(&bin.join(tool), &record(tool));
            }
            script(
                &bin.join("psql"),
                &format!(
                    "{}\ncase \"$*\" in *to_regclass*) echo 't|t|9000000' ;; *) echo '26|2|5|0' ;; esac",
                    record("psql")
                ),
            );
        }
        Self { root, layout }
    }

    fn job(&self, hooks: Hooks) -> Job<'_> {
        Job {
            layout: &self.layout,
            program: self.layout.programs().join("postgresql-19.0.0"),
            build: "19.0.0",
            port: 5999,
            password: "writer-secret",
            reader_password: "reader-secret",
            hooks,
        }
    }

    fn calls(&self) -> Vec<String> {
        lines(&self.root.path().join("calls"))
    }
}

#[tokio::test]
async fn an_upgrade_without_room_for_its_backup_changes_nothing() {
    let earlier = Earlier::new();
    let job = earlier.job(Hooks {
        available: Some(100_000_000),
        interrupt: None,
    });
    let message = job.run(&mut |_| {}).await.unwrap_err().error.message;
    assert!(message.contains("needs about 546 MB free"), "{message}");
    assert!(message.contains("100 MB are free"), "{message}");
    assert!(!record::pending(&earlier.layout));
    assert!(!earlier.layout.root.join("upgrades").exists());
    let calls = earlier.calls();
    assert!(calls[0].starts_with("18.7.0 postgres -D "), "{calls:?}");
    // It was read with the earlier build, stopped cleanly and not backed up.
    assert_eq!(calls.last().unwrap(), "18.7.0 postgres stopped");
    assert!(!calls.iter().any(|call| call.contains("pg_dump")));
    assert!(!calls.iter().any(|call| call.contains("secret")));
    assert_eq!(
        database::found(&earlier.layout.postgres(), 19),
        Found::Earlier {
            major: 18,
            build: "18.7.0".to_owned()
        }
    );
}

#[tokio::test]
async fn an_upgrade_needs_the_earlier_build_and_says_how_to_move_without_it() {
    let earlier = Earlier::new();
    std::fs::remove_dir_all(earlier.layout.programs().join("postgresql-18.7.0")).unwrap();
    let message = earlier
        .job(Hooks::default())
        .run(&mut |_| {})
        .await
        .unwrap_err()
        .error
        .message;
    assert!(
        message.contains("needs the PostgreSQL 18.7.0 programs that created it"),
        "{message}"
    );
    assert!(message.contains("`mash export DIRECTORY`"), "{message}");
    assert!(!record::pending(&earlier.layout));
    assert_eq!(earlier.calls(), Vec::<String>::new());
}

#[tokio::test]
async fn a_current_database_or_none_needs_no_upgrade() {
    let earlier = Earlier::new();
    std::fs::write(earlier.layout.postgres().join(BUILD_FILE), "19.0.0\n").unwrap();
    std::fs::write(earlier.layout.postgres().join("PG_VERSION"), "19\n").unwrap();
    assert!(
        earlier
            .job(Hooks::default())
            .run(&mut |_| {})
            .await
            .unwrap()
            .is_none()
    );
    std::fs::remove_dir_all(earlier.layout.postgres()).unwrap();
    assert!(
        earlier
            .job(Hooks::default())
            .run(&mut |_| {})
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(earlier.calls(), Vec::<String>::new());
}

#[tokio::test]
async fn after_the_exchange_a_start_only_goes_forward_and_stops_on_lost_history() {
    let earlier = Earlier::new();
    let layout = &earlier.layout;
    // Stopped after the exchange, with history the upgraded database lacks.
    let mut state = upgrade(Step::Switched);
    state.before = Some(Contents {
        schema: 26,
        chats: 3,
        messages: 5,
        records: 0,
    });
    state.write(layout).unwrap();
    std::fs::rename(layout.postgres(), state.kept(layout)).unwrap();
    data_directory(&layout.postgres(), "19", Some("19.0.0"));
    let message = earlier
        .job(Hooks::default())
        .run(&mut |_| {})
        .await
        .unwrap_err()
        .error
        .message;
    assert!(
        message.contains("holds 2 chats, 5 messages and 0 saved memories at schema 26, and the earlier one held 3 chats"),
        "{message}"
    );
    assert!(message.contains("must not be started"), "{message}");
    // Nothing of the earlier build ran, and nothing was put back.
    let calls = earlier.calls();
    assert!(
        calls.iter().all(|call| call.starts_with("19.0.0 ")),
        "{calls:?}"
    );
    assert_eq!(calls.last().unwrap(), "19.0.0 postgres stopped");
    assert_eq!(Upgrade::read(layout).unwrap().unwrap().step, Step::Switched);
    assert_eq!(database::found(&layout.postgres(), 19), Found::Current);

    // With the history it should hold, it is verified and then finished.
    state.before = Some(Contents {
        schema: 26,
        chats: 2,
        messages: 5,
        records: 0,
    });
    state.write(layout).unwrap();
    let verified = earlier
        .job(Hooks::default())
        .run(&mut |_| {})
        .await
        .unwrap()
        .unwrap();
    assert_eq!(verified.step, Step::Verified);
    assert!(
        earlier.calls().iter().any(
            |call| call.starts_with("19.0.0 vacuumdb") && call.contains("--missing-stats-only")
        ),
        "{:?}",
        earlier.calls()
    );
    let receipt = verified.finish(layout, true).unwrap();
    assert!(!record::pending(layout));
    let told = super::told(&receipt);
    assert!(told.contains("from PostgreSQL 18.7.0 to 19.0.0"), "{told}");
    assert!(told.contains("rm -rf '"), "{told}");
    assert!(told.contains("must never be started again"), "{told}");
}

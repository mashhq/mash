use super::*;

fn target(root: &Path) -> Target {
    let home = root.join("user/.mash");
    Target {
        config: home.join("config.toml"),
        state: home.clone(),
        runtime: home.join("config.toml.runtimes"),
        models: home.join("models"),
        home,
        user: root.join("user"),
    }
}

fn populate(target: &Target) {
    let home = &target.home;
    std::fs::create_dir_all(home.join("models/embedding")).unwrap();
    std::fs::create_dir_all(home.join("ingestion/pending")).unwrap();
    std::fs::create_dir_all(home.join("config.toml.runtimes")).unwrap();
    std::fs::create_dir_all(home.join("service-data")).unwrap();
    std::fs::create_dir_all(home.join("recall")).unwrap();
    for (name, bytes) in [
        ("config.toml", 10),
        ("config.toml.previous", 5),
        ("config.toml.bak", 4),
        ("ingestion/state.json", 100),
        ("ingestion.watch-lock", 20),
        ("ingestion.pass-request", 0),
        ("ingestion/pending/a", 3),
        ("models/embedding/model.onnx", 40),
        ("node.env", 7),
        ("usage.sqlite3", 8),
        ("usage.sqlite3-wal", 3),
        ("usage.sqlite3.bak", 4),
        ("dashboard.env", 2),
        ("notes.txt", 1),
    ] {
        std::fs::write(home.join(name), vec![0; bytes]).unwrap();
    }
}

const PLAN: Request = Request { apply: false };

#[test]
fn a_plan_lists_sizes_and_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let target = target(root.path());
    populate(&target);
    let (items, kept) = files(&target, PLAN);
    let bytes = |content| {
        items
            .iter()
            .find(|item| item.content == content)
            .map(|item| item.bytes)
    };
    assert_eq!(bytes(Content::ClientState), Some(123));
    assert_eq!(bytes(Content::Configuration), Some(15));
    assert_eq!(bytes(Content::Models), Some(40));
    assert_eq!(bytes(Content::UsageLog), Some(11));
    assert!(items.iter().all(|item| item.outcome == Outcome::Planned));
    // What Mash's local commands did not create is named and left.
    let left: Vec<_> = kept.iter().filter_map(|kept| kept.path.clone()).collect();
    assert_eq!(
        left,
        [
            target.home.join("config.toml.bak"),
            target.home.join("notes.txt"),
            target.home.join("service-data"),
            target.home.join("usage.sqlite3.bak")
        ]
    );
    assert!(target.state.join("ingestion/state.json").exists() && target.models.exists());
}

#[test]
fn applying_removes_what_mash_created_and_leaves_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let target = target(root.path());
    populate(&target);
    let apply = Request { apply: true };
    let (items, _) = files(&target, apply);
    assert!(items.iter().all(|item| item.outcome == Outcome::Removed));
    let mut left: Vec<_> = std::fs::read_dir(&target.home)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "config.toml.bak",
            "notes.txt",
            "service-data",
            "usage.sqlite3.bak"
        ]
    );

    // With nothing foreign in it, the directory itself goes too.
    populate(&target);
    std::fs::remove_file(target.home.join("config.toml.bak")).unwrap();
    std::fs::remove_file(target.home.join("notes.txt")).unwrap();
    std::fs::remove_dir(target.home.join("service-data")).unwrap();
    std::fs::remove_file(target.home.join("usage.sqlite3.bak")).unwrap();
    files(&target, apply);
    assert!(!target.home.exists());
    assert!(target.user.exists());
}

#[test]
fn a_path_holding_the_home_directory_is_never_deleted() {
    let root = tempfile::tempdir().unwrap();
    let mut target = target(root.path());
    populate(&target);
    // `--models-dir` naming the home directory, or anything above it.
    for models in [target.user.clone(), root.path().to_path_buf()] {
        target.models = models;
        let (items, _) = files(&target, Request { apply: true });
        let models = items
            .iter()
            .find(|item| item.content == Content::Models)
            .unwrap();
        assert!(
            matches!(&models.outcome, Outcome::Failed { message } if message.contains("refusing")),
            "{models:?}"
        );
    }
    assert!(target.user.exists());
    assert!(remove(Path::new("relative"), &target.user).is_err());
}

#[test]
fn the_binary_is_removed_by_whatever_installed_it() {
    for (path, expected) in [
        (
            "/opt/homebrew/Cellar/mash/0.1.0/bin/mash",
            "brew uninstall mash",
        ),
        ("/home/linuxbrew/.linuxbrew/bin/mash", "brew uninstall mash"),
        (
            "C:\\Users\\me\\scoop\\apps\\mash\\current\\mash.exe",
            "scoop uninstall mash",
        ),
        ("/home/me/.cargo/bin/mash", "cargo uninstall mash"),
        ("/usr/bin/mash", "sudo apt remove mash-cli"),
        (
            "/home/me/.local/bin/mash",
            "Delete /home/me/.local/bin/mash",
        ),
    ] {
        assert_eq!(binary(Some(Path::new(path))).remove, expected, "{path}");
    }
    let root = tempfile::tempdir().unwrap();
    let mash = root.path().join("mash");
    let server = root
        .path()
        .join(format!("mash-server{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&server, "").unwrap();
    assert_eq!(
        binary(Some(&mash)).remove,
        format!("Delete {} and {}", mash.display(), server.display())
    );
}

#[test]
fn a_failed_step_makes_the_run_incomplete() {
    let mut response = Response {
        applied: true,
        services: vec![],
        agents: vec![Connection {
            agent: Agent::Codex,
            mcp: Some(Step {
                removal: Agent::Codex.remove_mcp(),
                outcome: Outcome::Removed,
            }),
            plugin: None,
        }],
        paths: vec![],
        kept: vec![],
        binary: binary(None),
        next: vec![],
    };
    assert!(!response.incomplete());
    response.agents[0].plugin = Some(Step {
        removal: Agent::Codex.remove_plugin(),
        outcome: Outcome::Failed {
            message: "offline".into(),
        },
    });
    assert!(response.incomplete());
    let apply = Request { apply: true };
    let steps = next(&response, apply, false, 2);
    assert!(steps[0].contains("failed"), "{steps:?}");
    assert!(steps.iter().any(|step| step.contains("2 Mash process")));
    // A failed run asks for the retry before removing the program.
    assert!(
        steps
            .last()
            .unwrap()
            .starts_with("After retrying the failed steps, remove the Mash program"),
        "{steps:?}"
    );
}

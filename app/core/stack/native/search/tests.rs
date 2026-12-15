use super::super::owner::Policy;
use super::super::state::{Child, Phase, State};
use super::super::tests::{QUICK, SETTINGS_TEXT, Service, run, until};
use super::*;
use std::path::Path;

const WORKER: &str = "MASH_EMBEDDINGS=remote\nMASH_EMBEDDINGS_URL=https://worker.example/embed\nMASH_EMBEDDING_TOKEN=worker-secret\nMASH_MODELS_DIR=/home/ada/.mash/models\n";

fn remote() -> Search {
    Search::from_settings(&format!("{SETTINGS_TEXT}{WORKER}")).unwrap()
}

#[test]
fn search_by_meaning_is_off_unless_the_settings_ask_for_it() {
    assert_eq!(Search::from_settings(SETTINGS_TEXT).unwrap(), Search::Words);
    let off = format!("{SETTINGS_TEXT}MASH_EMBEDDINGS=off\n");
    assert_eq!(Search::from_settings(&off).unwrap(), Search::Words);
    let local = format!("{SETTINGS_TEXT}MASH_EMBEDDINGS=local\nMASH_MODELS_DIR=/m\n");
    assert_eq!(
        Search::from_settings(&local).unwrap(),
        Search::Local {
            models: PathBuf::from("/m")
        }
    );
    assert_eq!(
        remote(),
        Search::Remote {
            models: PathBuf::from("/home/ada/.mash/models"),
            url: "https://worker.example/embed".to_owned(),
            token: "worker-secret".to_owned(),
        }
    );
}

#[test]
fn a_service_searching_words_is_given_the_models_directory_when_it_exists() {
    let models = tempfile::tempdir().unwrap();
    let settings = format!(
        "{SETTINGS_TEXT}MASH_MODELS_DIR={}\n",
        models.path().display()
    );
    let search = Search::from_settings(&settings).unwrap();
    assert_eq!(search, Search::Words);
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    assert_eq!(layout.models(), Path::new("/home/ada/.mash/models"));
    assert_eq!(
        search.arguments(&settings, &layout),
        [
            OsString::from("--models-dir"),
            models.path().as_os_str().to_owned()
        ]
    );
    // Without the setting, Mash's own models directory, which is not there.
    assert_eq!(
        Search::Words.arguments(SETTINGS_TEXT, &layout),
        Vec::<OsString>::new()
    );
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(home.path().join("models")).unwrap();
    let layout = Layout::new(&home.path().join("service"));
    assert_eq!(
        Search::Words.arguments(SETTINGS_TEXT, &layout),
        [
            OsString::from("--models-dir"),
            home.path().join("models").into_os_string()
        ]
    );
}

#[test]
fn a_remote_worker_needs_an_https_address_and_its_token() {
    for (settings, expected) in [
        (
            WORKER.replace("MASH_EMBEDDINGS_URL=https://worker.example/embed\n", ""),
            "needs MASH_EMBEDDINGS_URL",
        ),
        (
            WORKER.replace("https://", "http://"),
            "needs MASH_EMBEDDINGS_URL",
        ),
        (
            WORKER.replace("MASH_EMBEDDING_TOKEN=worker-secret\n", ""),
            "needs the worker's token as MASH_EMBEDDING_TOKEN",
        ),
        (
            "MASH_EMBEDDINGS=gpu\n".to_owned(),
            "use off, local or remote",
        ),
    ] {
        let error = Search::from_settings(&format!("{SETTINGS_TEXT}{settings}")).unwrap_err();
        assert_eq!(error.error.kind, crate::ErrorKind::Configuration);
        assert!(
            error.error.message.contains(expected),
            "{}",
            error.error.message
        );
    }
}

#[test]
fn the_server_is_told_the_recipe_the_models_and_the_token_by_name_only() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let search = remote();
    let text = super::super::children::server_config(&layout, SETTINGS_TEXT, false, &search, None)
        .unwrap();
    assert!(!text.contains("worker-secret"));
    let config: toml::Table = text.parse().unwrap();
    assert_eq!(
        config["views"]["build"]["representations"].as_str(),
        Some("lexical-and-dense")
    );
    let embeddings: mash_search::config::Embeddings =
        config["embeddings"].clone().try_into().unwrap();
    embeddings.validate().unwrap();
    assert_eq!(
        config["embeddings"]["token_env"].as_str(),
        Some(EMBEDDING_TOKEN)
    );

    let plan = super::super::children::plan(
        &layout,
        SETTINGS_TEXT,
        Path::new("/opt/mash/mash-server"),
        None,
        &search,
        &[OsString::from("--activate-views")],
        "9.9.9",
    )
    .unwrap();
    let server = plan
        .launches
        .iter()
        .find(|launch| launch.child == Child::Server)
        .unwrap();
    assert_eq!(
        server.arguments[2..],
        ["--models-dir", "/home/ada/.mash/models"].map(OsString::from)
    );
    assert_eq!(server.once, [OsString::from("--activate-views")]);
    assert!(
        server
            .environment
            .contains(&(EMBEDDING_TOKEN.to_owned(), "worker-secret".to_owned()))
    );
    for launch in plan
        .launches
        .iter()
        .filter(|launch| launch.child != Child::Server)
    {
        assert_eq!(launch.once, Vec::<OsString>::new());
        assert!(
            !launch
                .environment
                .iter()
                .any(|(name, _)| name == EMBEDDING_TOKEN)
        );
    }
}

#[test]
fn the_search_documents_are_rebuilt_once_for_each_change() {
    let service = Service::new();
    let layout = &service.layout;
    let rebuild = ["--activate-views", "--replay-views"].map(OsString::from);
    // A service that has only searched words starts as it always did.
    assert_eq!(
        activation(layout, &Search::Words).unwrap(),
        Vec::<OsString>::new()
    );
    assert_eq!(
        activation(layout, &Search::Words).unwrap(),
        Vec::<OsString>::new()
    );
    // Turning meaning on rebuilds once, however often it starts afterwards.
    assert_eq!(activation(layout, &remote()).unwrap(), rebuild);
    assert_eq!(
        activation(layout, &remote()).unwrap(),
        Vec::<OsString>::new()
    );
    let mode = std::fs::metadata(layout.search_applied())
        .unwrap()
        .permissions();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
        0o600
    );
    // Turning it off again is a change too.
    assert_eq!(activation(layout, &Search::Words).unwrap(), rebuild);
    // A new service asked for meaning from the start rebuilds its empty views.
    std::fs::remove_file(layout.search_applied()).unwrap();
    assert_eq!(activation(layout, &remote()).unwrap(), rebuild);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_after_a_crash_does_not_repeat_the_first_starts_arguments() {
    let service = Service::new();
    let calls = service.root.path().join("server-arguments");
    // The server records its arguments, exits the first time and then stays.
    let server = format!(
        "echo \"$*\" >> '{calls}'\n[ \"$(wc -l < '{calls}')\" -lt 2 ] && exit 3\n{}",
        service.steady(Child::Server),
        calls = calls.display()
    );
    let mut plan = service.plan_of(vec![
        (Child::Postgres, service.steady(Child::Postgres)),
        (Child::Qdrant, service.steady(Child::Qdrant)),
        (Child::Server, server),
    ]);
    for launch in &mut plan.launches {
        if launch.child == Child::Server {
            launch.once = vec!["--replay-views".into()];
        }
    }
    let (stop, owner) = run(plan, Policy { limit: 5, ..QUICK });
    until("the server stays after one restart", || {
        State::read(&service.layout).is_some_and(|state| {
            let server = state.child(Child::Server).unwrap();
            server.phase == Phase::Running && server.restarts == 1
        })
    })
    .await;
    let recorded = std::fs::read_to_string(&calls).unwrap();
    assert_eq!(recorded.lines().collect::<Vec<_>>(), ["--replay-views", ""]);
    stop.send(()).unwrap();
    owner.await.unwrap().unwrap();
}

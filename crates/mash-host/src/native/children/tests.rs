//! The service is described twice: for containers in `deployment/compose`
//! (`compose.yaml`, `server.toml`, `insights.Dockerfile`) and for the native
//! runtime in `children.rs`. These tests read both and fail when one gains,
//! loses or changes a setting or an environment variable the other does not
//! have. Each difference that is meant is listed here with its reason; a new
//! one has to be added to a list, which is the point.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
mod reports;

const COMPOSE: &str = include_str!("../../../../../deployment/compose/compose.yaml");
const SERVER_TOML: &str = include_str!("../../../../../deployment/compose/server.toml");
const INSIGHTS_IMAGE: &str = include_str!("../../../../../deployment/compose/insights.Dockerfile");

/// A service with the Insights runtime on. `MASH_INSIGHTS_URL` is what a
/// container service's settings hold then; the native service ignores it.
const SETTINGS: &str = "MASH_RUNTIME=native\nMASH_POSTGRES_PASSWORD=writer-secret\nMASH_ANALYTICS_POSTGRES_PASSWORD=reader-secret\nMASH_QDRANT_KEY=search-secret\nMASH_NODE_TOKEN=machine-secret\nMASH_BIND_ADDRESS=127.0.0.1\nMASH_PORT=8787\nMASH_POSTGRES_PORT=5999\nMASH_QDRANT_PORT=6999\nMASH_QDRANT_GRPC_PORT=7999\nMASH_INSIGHTS_PORT=8999\nMASH_INSIGHTS_TOKEN=runtime-secret\nMASH_INSIGHTS_URL=http://insights:8790\n";

/// Where a container reaches each of the others, and where the native
/// service's programs listen instead: service names on the stack's network
/// against loopback ports chosen at the first start.
const ADDRESSES: [(&str, &str); 4] = [
    ("postgres:5432", "127.0.0.1:5999"),
    ("qdrant:6333", "127.0.0.1:6999"),
    ("qdrant:6334", "127.0.0.1:7999"),
    ("insights:8790", "127.0.0.1:8999"),
];

/// The lines of one service in the Compose file, without its own line.
fn service(name: &str) -> Vec<&'static str> {
    let lines: Vec<&str> = COMPOSE.lines().collect();
    let start = lines
        .iter()
        .position(|line| *line == format!("  {name}:"))
        .unwrap_or_else(|| panic!("compose.yaml has no service `{name}`"));
    lines[start + 1..]
        .iter()
        .take_while(|line| {
            line.is_empty() || line.starts_with("   ") || line.trim().starts_with('#')
        })
        .copied()
        .collect()
}

/// A service's `environment:` mapping, values as written.
fn environment(name: &str) -> BTreeMap<String, String> {
    let lines = service(name);
    let start = lines
        .iter()
        .position(|line| *line == "    environment:")
        .unwrap_or_else(|| panic!("service `{name}` has no environment"));
    let found: BTreeMap<String, String> = lines[start + 1..]
        .iter()
        .take_while(|line| line.starts_with("      "))
        // A comment explains a variable; it is not one.
        .filter(|line| !line.trim_start().starts_with('#'))
        .map(|line| {
            let (key, value) = line.trim().split_once(": ").expect("KEY: value");
            (key.to_owned(), value.trim_matches('\'').to_owned())
        })
        .collect();
    assert!(
        !found.is_empty(),
        "service `{name}` has an empty environment"
    );
    found
}

/// A Compose value with each `${NAME:?…}` replaced by the settings' value.
fn substituted(value: &str) -> String {
    let mut text = value.to_owned();
    while let Some(start) = text.find("${") {
        let end = start + text[start..].find('}').expect("closed ${");
        let name = text[start + 2..end].split(':').next().unwrap().to_owned();
        let given = crate::files::setting(SETTINGS, &name)
            .unwrap_or_else(|| panic!("the test settings hold no {name}"));
        text.replace_range(start..=end, given);
    }
    text
}

fn launches() -> BTreeMap<Child, Launch> {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    plan(
        &layout,
        SETTINGS,
        Path::new("/opt/mash/mash-server"),
        Some(Path::new("/opt/insights/bin/mash-insights")),
        &Search::Words,
        &[],
        "9.9.9",
    )
    .unwrap()
    .launches
    .into_iter()
    .map(|launch| (launch.child, launch))
    .collect()
}

#[test]
fn shutdown_budgets_cover_all_children_and_the_manager_command() {
    use super::super::shutdown;
    let children = launches();
    let total: std::time::Duration = children.values().map(|launch| launch.grace).sum();
    assert!(shutdown::OWNER > total);
    assert!(shutdown::COMMAND > shutdown::OWNER);
    assert_eq!(
        children[&Child::Postgres].grace,
        std::time::Duration::from_mins(10)
    );
    assert_eq!(children[&Child::Postgres].stop, Signal::Interrupt);
}

fn given(launch: &Launch) -> BTreeMap<String, String> {
    launch.environment.iter().cloned().collect()
}

fn names(map: &BTreeMap<String, String>) -> BTreeSet<&str> {
    map.keys().map(String::as_str).collect()
}

#[test]
fn the_server_gets_the_same_environment_in_containers_and_natively() {
    let compose = environment("mash");
    let native = given(&launches()[&Child::Server]);
    // Native only: the Insights runtime listens on a loopback port any
    // local program can reach, so it asks for a token the server holds. In
    // the stack only the server can reach it, and it asks for none.
    let native_only = BTreeSet::from(["MASH_INSIGHTS_TOKEN"]);
    // Containers only: the annotation key, which the native server reads
    // from the node's own variable or Mash's saved copy, and the revision
    // that has Compose recreate the server for a changed server.toml, where
    // the native owner is started again (`annotation::kept`).
    let container_only = BTreeSet::from(["MASH_ANNOTATION_KEY", "MASH_SERVER_REVISION"]);
    let mut expected = names(&compose);
    expected.retain(|name| !container_only.contains(name));
    expected.extend(&native_only);
    assert_eq!(names(&native), expected);
    for (name, written) in compose
        .iter()
        .filter(|(name, _)| !container_only.contains(name.as_str()))
    {
        // The same value once the stack's service names are put where the
        // native programs' loopback addresses are.
        let mut ours = native[name].clone();
        for (container, loopback) in ADDRESSES {
            ours = ours.replace(loopback, container);
        }
        assert_eq!(ours, substituted(written), "{name}");
    }
}

#[test]
fn the_server_gets_the_same_settings_in_containers_and_natively() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let compose: toml::Table = SERVER_TOML.parse().unwrap();
    let native: toml::Table = server_config(&layout, SETTINGS, true, &Search::Words, None)
        .unwrap()
        .parse()
        .unwrap();
    // Native only: see the token above.
    let native_only = BTreeSet::from(["insights_token_env"]);
    // In both, with values that are meant to differ: the container listens
    // on every address of its own network namespace and Compose publishes
    // the port, where the native server binds the saved address itself; and
    // each keeps its data where its runtime gives it room.
    let differing = BTreeSet::from(["listen", "data_dir", "insights_reports_dir"]);
    let keys = |table: &toml::Table| -> BTreeSet<String> { table.keys().cloned().collect() };
    let mut expected = keys(&compose);
    expected.extend(native_only.iter().map(|key| (*key).to_owned()));
    assert_eq!(keys(&native), expected);
    for (key, value) in &compose {
        if differing.contains(key.as_str()) {
            assert_ne!(
                &native[key], value,
                "{key} is listed as differing and does not"
            );
        } else {
            assert_eq!(&native[key], value, "{key}");
        }
    }
    assert_eq!(native["listen"].as_str(), Some("127.0.0.1:8787"));
    assert_eq!(
        native["insights_reports_dir"].as_str(),
        layout.insights_data().join("reports").to_str()
    );
    assert_eq!(
        compose["insights_reports_dir"].as_str(),
        Some("/var/lib/mash-insights/reports")
    );
    // Every variable a setting names is one the server is given.
    let server = given(&launches()[&Child::Server]);
    for (key, value) in &native {
        if key.ends_with("_env") {
            assert!(server.contains_key(value.as_str().unwrap()), "{key}");
        }
    }
    let node = &native["nodes"].as_array().unwrap()[0];
    assert!(server.contains_key(node["token_env"].as_str().unwrap()));
}

#[test]
fn qdrant_and_postgresql_get_what_their_containers_get() {
    let compose = environment("qdrant");
    let native = given(&launches()[&Child::Qdrant]);
    // Native only: the container listens on its own network at Qdrant's
    // default ports and keeps its data on a volume at the default path;
    // the native one is told a loopback address, its ports and its paths.
    let native_only = BTreeSet::from([
        "QDRANT__SERVICE__HOST",
        "QDRANT__SERVICE__HTTP_PORT",
        "QDRANT__SERVICE__GRPC_PORT",
        "QDRANT__STORAGE__STORAGE_PATH",
        "QDRANT__STORAGE__SNAPSHOTS_PATH",
    ]);
    let mut expected = names(&compose);
    expected.extend(&native_only);
    assert_eq!(names(&native), expected);
    for (name, written) in &compose {
        assert_eq!(native[name], substituted(written), "{name}");
    }

    // PostgreSQL's settings are its command line in both.
    let command = service("postgres")
        .into_iter()
        .find_map(|line| line.trim().strip_prefix("command: [")?.strip_suffix(']'))
        .expect("the postgres service states its command");
    let stated = |arguments: Vec<String>| -> BTreeSet<String> {
        arguments
            .windows(2)
            .filter(|pair| pair[0] == "-c")
            .map(|pair| pair[1].clone())
            .collect()
    };
    // A flow sequence's items, split at commas outside single quotes.
    let mut items = vec![String::new()];
    let mut quoted = false;
    for character in command.chars() {
        match character {
            '\'' => quoted = !quoted,
            ',' if !quoted => items.push(String::new()),
            _ => items.last_mut().unwrap().push(character),
        }
    }
    let compose = stated(items.iter().map(|item| item.trim().to_owned()).collect());
    let native = stated(
        launches()[&Child::Postgres]
            .arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect(),
    );
    // Native only: the container's PostgreSQL is reached on the stack's
    // internal network at the default port; the native one is put on a
    // loopback port of its own, with no Unix socket.
    let native_only = BTreeSet::from([
        "port=5999".to_owned(),
        "listen_addresses=127.0.0.1".to_owned(),
        "unix_socket_directories=".to_owned(),
    ]);
    assert!(!compose.is_empty());
    assert_eq!(native, &compose | &native_only);
}

#[test]
fn the_insights_runtime_gets_what_its_image_sets() {
    // The image's last `ENV` block and its entry point.
    let lines: Vec<&str> = INSIGHTS_IMAGE.lines().collect();
    let start = lines
        .iter()
        .rposition(|line| line.starts_with("ENV "))
        .unwrap();
    let image: BTreeMap<String, String> = lines[start..]
        .iter()
        .take_while(|line| line.starts_with("ENV ") || line.starts_with("    "))
        .map(|line| {
            let pair = line
                .trim_start_matches("ENV ")
                .trim()
                .trim_end_matches('\\')
                .trim();
            let (name, value) = pair.split_once('=').expect("NAME=value");
            (name.to_owned(), value.to_owned())
        })
        .collect();
    let launch = &launches()[&Child::Insights];
    let native = given(launch);
    // Image only: the container's user has a home of its own; the native
    // runtime is this user's process.
    let image_only = BTreeSet::from(["HOME"]);
    // Native only: the token, as for the server.
    let native_only = BTreeSet::from(["MASH_INSIGHTS_TOKEN"]);
    // In both, differing: each keeps numba's cache beside its reports.
    let differing = BTreeSet::from(["NUMBA_CACHE_DIR"]);
    let mut expected: BTreeSet<&str> = names(&image).difference(&image_only).copied().collect();
    expected.extend(&native_only);
    assert_eq!(names(&native), expected);
    for (name, value) in &image {
        if !image_only.contains(name.as_str()) && !differing.contains(name.as_str()) {
            assert_eq!(&native[name], value, "{name}");
        }
    }
    let entry = lines
        .iter()
        .find(|line| line.starts_with("ENTRYPOINT "))
        .unwrap();
    let image: Vec<String> = entry
        .trim_start_matches("ENTRYPOINT [")
        .trim_end_matches(']')
        .split(", ")
        .skip(1)
        .map(|part| part.trim_matches('"').to_owned())
        .collect();
    let native: Vec<String> = launch
        .arguments
        .iter()
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    // The same options; the address and the reports directory are each
    // runtime's own.
    assert_eq!(image.len(), native.len());
    assert_eq!((&image[0], &image[2]), (&native[0], &native[2]));
    assert_eq!(image[1], "0.0.0.0:8790");
    assert_eq!(native[1], "127.0.0.1:8999");
}

fn annotating() -> NodeAssistant {
    let assistant: crate::config::Assistant = toml::from_str(
        "base_url = 'https://openrouter.ai/api/v1'\ntoken_env = 'MASH_ASSISTANT_KEY'\nmodel = 'example/model'\nreasoning_effort = 'low'\nannotate = true\n",
    )
    .unwrap();
    NodeAssistant::from_assistant(assistant)
}

#[test]
fn a_node_that_lets_the_service_annotate_names_its_own_assistant_for_it() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let annotating = annotating();
    let written =
        server_config(&layout, SETTINGS, true, &Search::Words, Some(&annotating)).unwrap();
    let parsed: crate::shared::server::configuration::Configuration =
        toml::from_str(&written).unwrap();
    let annotation = parsed.annotation.unwrap();
    assert_eq!(annotation.base_url, "https://openrouter.ai/api/v1");
    assert_eq!(annotation.token_env, "MASH_ASSISTANT_KEY");
    assert_eq!(annotation.model, "example/model");
    assert!(annotation.group(GROUP).is_some());
    // Its model requests go through the service's gateway with the same key.
    let gateway = parsed.assistant.unwrap();
    assert_eq!(gateway.base_url, "https://openrouter.ai/api/v1");
    assert_eq!(gateway.token_env, "MASH_ASSISTANT_KEY");
    assert_eq!(
        gateway.reasoning_effort,
        Some(crate::config::ReasoningEffort::Low)
    );
    assert!(gateway.group(GROUP).is_some());
    // Without an assistant the service annotates nothing and has no gateway.
    let plain: crate::shared::server::configuration::Configuration =
        toml::from_str(&server_config(&layout, SETTINGS, true, &Search::Words, None).unwrap())
            .unwrap();
    assert!(plain.annotation.is_none() && plain.assistant.is_none());
}

#[test]
fn the_server_annotates_alike_in_containers_and_natively() {
    let layout = Layout::new(Path::new("/home/ada/.mash/service"));
    let annotating = annotating();
    let native: toml::Table =
        server_config(&layout, SETTINGS, true, &Search::Words, Some(&annotating))
            .unwrap()
            .parse()
            .unwrap();
    let (compose, settings) =
        super::super::super::annotation::compose_files(SERVER_TOML, Some(&annotating));
    let compose: toml::Table = compose.parse().unwrap();
    // The same table, but for the variable the key is read from: the
    // container is given it under its own name.
    for table in ["annotation", "assistant"] {
        let mut expected = native[table].clone();
        expected["token_env"] = toml::Value::String("MASH_ANNOTATION_KEY".into());
        assert_eq!(compose[table], expected, "{table}");
    }
    let checked: crate::shared::server::configuration::Configuration =
        toml::from_str(&toml::to_string(&compose).unwrap()).unwrap();
    assert!(checked.annotation.unwrap().group(GROUP).is_some());
    // The variable it names is one the server's container is given, and the
    // settings name the file's revision, which changes with it.
    assert!(environment("mash").contains_key("MASH_ANNOTATION_KEY"));
    let (plain, plain_settings) = super::super::super::annotation::compose_files(SERVER_TOML, None);
    assert_eq!(plain, SERVER_TOML);
    assert_ne!(settings.lines().next(), plain_settings.lines().next());
    assert!(plain_settings.starts_with("MASH_SERVER_REVISION="));
    // A service without containers keeps its owner only while the file it
    // wrote annotates as the node asks.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("server.toml");
    std::fs::write(
        &path,
        server_config(&layout, SETTINGS, true, &Search::Words, None).unwrap(),
    )
    .unwrap();
    assert!(super::super::super::annotation::kept(&path, None));
    assert!(!super::super::super::annotation::kept(
        &path,
        Some(&annotating)
    ));
    std::fs::write(
        &path,
        server_config(&layout, SETTINGS, true, &Search::Words, Some(&annotating)).unwrap(),
    )
    .unwrap();
    assert!(super::super::super::annotation::kept(
        &path,
        Some(&annotating)
    ));
    assert!(!super::super::super::annotation::kept(&path, None));
    // Turning annotation off, or choosing another model, changes the file
    // the owner was started with, so it is started again.
    let mut unannotated = annotating.assistant.clone();
    unannotated.annotate = false;
    let mut other = annotating.assistant.clone();
    other.model = "example/other".into();
    for changed in [unannotated, other] {
        let changed = NodeAssistant::from_assistant(changed);
        assert!(!super::super::super::annotation::kept(
            &path,
            Some(&changed)
        ));
    }
}

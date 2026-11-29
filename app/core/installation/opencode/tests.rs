use super::super::{Agent, collect};
// The tests that run a stand-in `opencode` need Unix permissions.
#[cfg(unix)]
use super::super::{Connection, Expectation, Registration, clients};
use super::*;

/// An environment whose PATH has a stand-in `opencode` and the system's
/// Python, which the hook scripts need.
fn environment(root: &Path) -> Environment {
    let bin = root.join("bin");
    write(&bin.join("opencode"), "discovery-only test fixture");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(bin.join("opencode"), std::fs::Permissions::from_mode(0o700))
            .unwrap();
    }
    let mut path = bin.into_os_string();
    path.push(":/usr/bin:/bin");
    Environment {
        home: root.to_path_buf(),
        codex: root.join(".codex"),
        claude: root.join(".claude"),
        copilot: root.join(".copilot"),
        opencode: root.join(".config/opencode"),
        bundle: root.join(".mash/plugin/opencode"),
        antigravity: root.join(".gemini/config"),
        antigravity_bundle: root.join(".mash/plugin/antigravity"),
        cursor: root.join(".cursor"),
        cursor_bundle: root.join(".mash/plugin/cursor"),
        cwd: root.join("project"),
        path,
    }
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

fn states(client: &Client, component: Component) -> Vec<State> {
    client
        .findings
        .iter()
        .filter(|finding| finding.component == component)
        .map(|finding| finding.state)
        .collect()
}

/// The config as `opencode mcp add` and `opencode plugin -g` leave it, with
/// the comments and trailing commas a person may add to a `.jsonc`.
fn config(command: &str, plugin: Option<&Path>) -> String {
    let plugin = plugin.map_or_else(String::new, |plugin| {
        format!(
            "  \"plugin\": [\n    \"opencode-other-plugin\", // someone else's\n    {},\n  ],\n",
            serde_json::json!(plugin)
        )
    });
    format!(
        "{{\n  // Written by OpenCode; \"mcp\" below is /* not */ a comment.\n  \"$schema\": \"https://opencode.ai/config.json\",\n  \"provider\": {{ \"example\": {{ \"options\": {{ \"apiKey\": \"SECRET_OPENCODE_KEY\" }} }} }},\n  /* servers */\n  \"mcp\": {{\n    \"mash\": {{ \"type\": \"local\", \"command\": [{}, \"mcp\"], }},\n  }},\n{plugin}}}\n",
        serde_json::json!(command)
    )
}

#[cfg(unix)]
#[test]
fn installation_complete_opencode_setup_has_no_attention_findings() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    bundle::write(Kind::Opencode, &environment.bundle).unwrap();
    for file in FILES {
        let path = environment.opencode.join(file);
        write(&path, &config("/bin/true", Some(&environment.bundle)));
        // Unnamed, OpenCode is expected because its own config names Mash.
        let report = collect(Some(&environment), &[], &[]);
        assert_eq!(report.summary.attention, 0, "{file}: {report:?}");
        let client = &report.clients[3];
        assert_eq!(client.agent, Agent::Opencode);
        assert!(client.expected && client.expectation == Expectation::Configured);
        assert!(client.launch.is_some(), "{file}");
        assert_eq!(states(client, Component::Plugin), [State::Present]);
        assert_eq!(states(client, Component::Skill), [State::Present]);
        assert_eq!(states(client, Component::Hooks), [State::Present; 3]);
        assert_eq!(states(client, Component::Mcp), [State::Present]);
        assert_eq!(report.summary.clients[3].connection, Connection::Full);
        // Provider keys in the same file are never reported.
        assert!(
            !serde_json::to_string(&report)
                .unwrap()
                .contains("SECRET_OPENCODE_KEY")
        );
        assert_eq!(connection(&environment), (true, true));
        assert_eq!(
            clients::edited_files(&environment, Agent::Opencode),
            [path.clone(), environment.bundle.clone()]
        );
        std::fs::remove_file(path).unwrap();
    }
    // With no config yet, `opencode mcp add` creates the `.jsonc`.
    assert_eq!(
        edited_files(&environment)[0],
        environment.opencode.join("opencode.jsonc")
    );
}

#[cfg(unix)]
#[test]
fn installation_opencode_bundle_stale_incomplete_or_gone_needs_mash_init() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    write(
        &environment.opencode.join("opencode.json"),
        &config("/bin/true", Some(&environment.bundle)),
    );
    let inspect = || {
        let report = collect(Some(&environment), &[], &[]);
        let summary = &report.summary.clients[3];
        (
            states(&report.clients[3], Component::Plugin),
            summary.connection,
            summary.next_action.clone(),
        )
    };
    // Listed in the config, but the folder is gone.
    let (plugin, connection, action) = inspect();
    assert_eq!(plugin, [State::Missing]);
    assert_eq!(connection, Connection::McpOnly);
    let action = action.unwrap();
    assert!(action.contains("Run `mash init`"), "{action}");
    assert!(!action.contains("marketplace"), "{action}");

    bundle::write(Kind::Opencode, &environment.bundle).unwrap();
    assert_eq!(inspect().1, Connection::Full);
    // Written by a Mash whose plugin differed.
    write(&environment.bundle.join("version"), "another build");
    let (plugin, connection, action) = inspect();
    assert_eq!(plugin, [State::Outdated]);
    assert_eq!(connection, Connection::McpOnly);
    assert_eq!(action.as_deref(), Some(REPAIR));

    bundle::write(Kind::Opencode, &environment.bundle).unwrap();
    std::fs::remove_file(environment.bundle.join("hooks/prompt_recall.py")).unwrap();
    let report = collect(Some(&environment), &[Agent::Opencode], &[]);
    assert_eq!(
        states(&report.clients[0], Component::Plugin),
        [State::Missing]
    );
    assert_eq!(
        states(&report.clients[0], Component::Hooks),
        [State::Present, State::Missing, State::Present]
    );
}

#[cfg(unix)]
#[test]
fn installation_opencode_without_the_plugin_is_mcp_only_and_repaired_by_init() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    // A current folder that OpenCode's config does not list is not loaded.
    bundle::write(Kind::Opencode, &environment.bundle).unwrap();
    let path = environment.opencode.join("opencode.jsonc");
    write(&path, &config("/bin/true", None));
    let report = collect(Some(&environment), &[], &[]);
    let client = &report.clients[3];
    assert!(client.expected);
    assert_eq!(states(client, Component::Plugin), [State::Missing]);
    assert_eq!(states(client, Component::Hooks), Vec::new());
    assert_eq!(states(client, Component::Mcp), [State::Present]);
    let summary = &report.summary.clients[3];
    assert_eq!(summary.connection, Connection::McpOnly);
    assert_eq!(summary.missing, [Component::Plugin]);
    let action = summary.next_action.as_deref().unwrap();
    assert!(action.contains("Run `mash init`"), "{action}");
    // The whole report's next step is the same command, not a marketplace's.
    assert_eq!(report.summary.next_action.as_deref(), Some("mash init"));
    assert_eq!(connection(&environment), (true, false));

    // The plugin alone, with no registration: recorded by `mash init`, so
    // the missing registration is reported with the command that adds it.
    write(
        &path,
        &format!(
            "{{\"plugin\": [{}]}}",
            serde_json::json!(environment.bundle)
        ),
    );
    let report = collect(Some(&environment), &[], &[Agent::Opencode]);
    let client = &report.clients[0..][3];
    assert_eq!(client.expectation, Expectation::Recorded);
    assert_eq!(states(client, Component::Mcp), [State::Missing]);
    let remedy = client
        .findings
        .iter()
        .find(|finding| finding.component == Component::Mcp)
        .and_then(|finding| finding.remediation.clone())
        .unwrap();
    assert!(remedy.contains("opencode mcp add mash -- "), "{remedy}");
    assert_eq!(report.summary.clients[3].connection, Connection::None);
    assert_eq!(connection(&environment), (false, true));
}

#[cfg(unix)]
#[test]
fn installation_opencode_registration_is_read_from_either_file() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    let json = environment.opencode.join("opencode.json");
    let jsonc = environment.opencode.join("opencode.jsonc");
    let registration = || clients::registration(&environment, Agent::Opencode);
    assert_eq!(registration(), Registration::Unknown);
    write(&json, &config("/old/mash", None));
    assert_eq!(
        registration(),
        Registration::Stale {
            command: "/old/mash".into()
        }
    );
    // A missing executable is named with the command that replaces it:
    // OpenCode has no remove command to run first.
    let report = collect(Some(&environment), &[], &[]);
    let finding = report.clients[3]
        .findings
        .iter()
        .find(|finding| finding.component == Component::Mcp)
        .unwrap();
    assert_eq!(finding.state, State::Missing);
    let remedy = finding.remediation.as_deref().unwrap();
    assert!(remedy.contains("opencode mcp add mash -- "), "{remedy}");
    assert!(remedy.contains("which replaces the entry"), "{remedy}");
    assert!(!remedy.contains("&&"), "{remedy}");

    // OpenCode reads the `.jsonc` over the `.json`.
    let current = std::env::current_exe().unwrap();
    write(&jsonc, &config(&current.to_string_lossy(), None));
    assert_eq!(registration(), Registration::Current);
    // A remote server, a disabled one, and one with no command.
    write(
        &jsonc,
        r#"{"mcp": {"mash": {"type": "remote", "url": "https://example.test/mcp"}}}"#,
    );
    assert_eq!(registration(), Registration::Unknown);
    let mcp = |environment: &Environment| {
        states(
            &collect(Some(environment), &[Agent::Opencode], &[]).clients[0],
            Component::Mcp,
        )
    };
    assert_eq!(mcp(&environment), [State::Unverified]);
    write(
        &jsonc,
        r#"{"mcp": {"mash": {"type": "local", "command": ["/bin/true", "mcp"], "enabled": false}}}"#,
    );
    assert_eq!(mcp(&environment), [State::Disabled]);
    write(
        &jsonc,
        r#"{"mcp": {"mash": {"type": "local", "command": []}}}"#,
    );
    assert_eq!(mcp(&environment), [State::Invalid]);
}

#[test]
fn installation_opencode_malformed_config_and_project_override_are_findings() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    let path = environment.opencode.join("opencode.json");
    write(&path, "{\"mcp\": SECRET_OPENCODE_KEY");
    let report = collect(Some(&environment), &[Agent::Opencode], &[]);
    let client = &report.clients[0];
    assert_eq!(states(client, Component::Configuration), [State::Invalid]);
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("SECRET_OPENCODE_KEY")
    );
    // The unreadable file is still the one OpenCode's CLI would edit.
    assert_eq!(edited_files(&environment)[0], path);

    write(&path, &config("/bin/true", None));
    write(
        &environment.cwd.join("opencode.jsonc"),
        "{ /* project */ \"mcp\": {\"mash\": {\"type\": \"local\", \"command\": [\"other\"]}} }",
    );
    let report = collect(Some(&environment), &[Agent::Opencode], &[]);
    let client = &report.clients[0];
    assert_eq!(
        states(client, Component::Configuration),
        [State::Unverified]
    );
    assert!(client.launch.is_none());
}

#[test]
fn installation_opencode_plugin_entry_names_the_folder_as_a_path_or_url() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join(".mash/plugin/opencode");
    std::fs::create_dir_all(&folder).unwrap();
    let text = folder.to_string_lossy();
    assert!(names(&text, &folder));
    assert!(names(&format!("file://{text}"), &folder));
    assert!(names(&format!("{text}/"), &folder));
    assert!(!names("mash-opencode", &folder));
    assert!(!names("opencode-other-plugin@1.0.0", &folder));
    assert!(!names(&root.path().to_string_lossy(), &folder));
}

#[cfg(unix)]
#[test]
fn installation_opencode_2_registration_and_package_are_found() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    // As `opencode mcp add --global` of OpenCode 2 writes it, beside that
    // version's own `mcp` settings, before its plugin is installed.
    let path = environment.opencode.join("opencode.json");
    let config = |plugins: &str| {
        format!(
            r#"{{ "mcp": {{ "timeout": {{ "catalog": 30000 }}, "servers": {{
                "mash": {{ "type": "local", "command": ["/bin/true", "mcp"], "disabled": false }}
            }} }}, "plugins": [{plugins}] }}"#
        )
    };
    write(&path, &config(r#""opencode-other-plugin""#));
    let report = collect(Some(&environment), &[], &[]);
    let client = &report.clients[3];
    assert!(client.expected);
    assert_eq!(states(client, Component::Mcp), [State::Present]);
    assert_eq!(states(client, Component::Plugin), [State::Missing]);
    assert_eq!(report.summary.clients[3].connection, Connection::McpOnly);
    assert_eq!(connection(&environment), (true, false));
    assert!(server(&environment).is_some());

    // As `opencode plugin add` lists the package, as a name or with options,
    // from whichever repository and branch it was installed.
    for plugins in [
        r#""github:mashhq/mash#main::path:plugins/mash/opencode2""#,
        r#"{ "package": "github:me/fork#v1::path:plugins/mash/opencode2", "options": {} }"#,
    ] {
        write(&path, &config(plugins));
        // The package is nothing without the folder of skills and scripts.
        let _ = std::fs::remove_dir_all(&environment.bundle);
        let report = collect(Some(&environment), &[], &[]);
        assert_eq!(
            states(&report.clients[3], Component::Plugin),
            [State::Missing]
        );
        bundle::write(Kind::Opencode, &environment.bundle).unwrap();
        let report = collect(Some(&environment), &[], &[]);
        let client = &report.clients[3];
        assert_eq!(
            states(client, Component::Plugin),
            [State::Present],
            "{plugins}"
        );
        assert_eq!(states(client, Component::Skill), [State::Present]);
        let summary = &report.summary.clients[3];
        assert_eq!((summary.attention, summary.missing.len()), (0, 0));
        assert_eq!(summary.connection, Connection::Full);
    }

    // Switched off there, it is reported as a disabled registration.
    write(
        &path,
        r#"{ "mcp": { "servers": { "mash": { "command": ["/bin/true", "mcp"], "disabled": true } } } }"#,
    );
    assert_eq!(server(&environment).unwrap().enabled, Some(false));
    // The same name in a project's config is still an override.
    write(
        &environment.cwd.join("opencode.json"),
        r#"{ "mcp": { "servers": { "mash": { "command": ["/bin/false"] } } } }"#,
    );
    let report = collect(Some(&environment), &[], &[]);
    assert!(report.clients[3].launch.is_none());
}

use super::super::{Agent, collect};
// The tests that need a stand-in `agy` and the system's Python on PATH
// need Unix permissions.
#[cfg(unix)]
use super::super::{Connection, Expectation, Registration, clients};
use super::*;

/// The index of Antigravity among every agent's clients.
#[cfg(unix)]
const LAST: usize = 4;

/// An environment whose PATH has a stand-in `agy` and the system's Python,
/// which the hook scripts need.
fn environment(root: &Path) -> Environment {
    let bin = root.join("bin");
    write(&bin.join("agy"), "discovery-only test fixture");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(bin.join("agy"), std::fs::Permissions::from_mode(0o700)).unwrap();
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

/// `mcp_config.json` as `agy mcp add mash -- COMMAND mcp` leaves it, beside
/// someone else's server.
#[cfg(unix)]
fn registered(command: &str, disabled: bool) -> String {
    serde_json::json!({"mcpServers": {
        "mash": {"args": ["mcp"], "command": command, "disabled": disabled},
        "other": {"args": [], "command": "SECRET_OTHER_SERVER", "disabled": false},
    }})
    .to_string()
}

#[cfg(unix)]
#[test]
fn installation_complete_antigravity_setup_has_no_attention_findings() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    let installed = installed(&environment);
    // What `agy plugin install` copies, and what `agy mcp add` writes.
    bundle::write(Kind::Antigravity, &installed).unwrap();
    let path = mcp_path(&environment);
    write(&path, &registered("/bin/true", false));
    // Unnamed, Antigravity is expected because its own settings name Mash.
    let report = collect(Some(&environment), &[], &[]);
    assert_eq!(report.summary.attention, 0, "{report:?}");
    let client = &report.clients[LAST];
    assert_eq!(client.agent, Agent::Antigravity);
    assert!(client.expected && client.expectation == Expectation::Configured);
    assert!(client.data_directory_found);
    assert!(client.launch.is_some());
    assert_eq!(states(client, Component::Plugin), [State::Present]);
    assert_eq!(states(client, Component::Skill), [State::Present]);
    assert_eq!(states(client, Component::Hooks), [State::Present; 3]);
    assert_eq!(states(client, Component::Mcp), [State::Present]);
    assert_eq!(report.summary.clients[LAST].connection, Connection::Full);
    // Other servers in the same file are never reported.
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("SECRET_OTHER_SERVER")
    );
    assert_eq!(connection(&environment), (true, true));
    assert!(plugin_current(&environment));
    assert_eq!(
        clients::edited_files(&environment, Agent::Antigravity),
        [
            path,
            environment.antigravity.join("plugins"),
            environment.antigravity_bundle.clone()
        ]
    );

    // `agy plugin enable` leaves an explicit switch; so does a config
    // naming other plugins only.
    let switches = environment.antigravity.join("config.json");
    for text in [
        r#"{"plugins":{"mash":{"enabled":true}}}"#,
        r#"{"plugins":{"another":{"enabled":false}}}"#,
        r#"{"plugins":{}}"#,
        r#"{"plugins":null,"theme":"dark"}"#,
    ] {
        write(&switches, text);
        let report = collect(Some(&environment), &[], &[]);
        assert_eq!(report.summary.attention, 0, "{text}");
    }
}

#[cfg(unix)]
#[test]
fn installation_antigravity_plugin_disabled_stale_or_incomplete_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    let installed = installed(&environment);
    bundle::write(Kind::Antigravity, &installed).unwrap();
    write(&mcp_path(&environment), &registered("/bin/true", false));
    let inspect = || {
        let report = collect(Some(&environment), &[], &[]);
        let summary = &report.summary.clients[LAST];
        (
            states(&report.clients[LAST], Component::Plugin),
            summary.connection,
            summary.next_action.clone(),
        )
    };
    assert_eq!(inspect().1, Connection::Full);

    // `agy plugin disable mash` records the switch in config.json.
    let switches = environment.antigravity.join("config.json");
    write(&switches, r#"{"plugins":{"mash":{"enabled":false}}}"#);
    let (plugin, connection, action) = inspect();
    assert_eq!(plugin, [State::Present, State::Disabled]);
    assert_eq!(connection, Connection::McpOnly);
    let action = action.unwrap();
    assert!(action.contains("agy plugin enable mash"), "{action}");
    // The copy itself is still the one this binary writes.
    assert!(plugin_current(&environment));
    // An unreadable switch file is a finding, not a disabled plugin.
    write(&switches, "{\"plugins\": SECRET_SETTING");
    let report = collect(Some(&environment), &[Agent::Antigravity], &[]);
    let client = &report.clients[0];
    assert_eq!(states(client, Component::Configuration), [State::Invalid]);
    assert_eq!(states(client, Component::Plugin), [State::Present]);
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("SECRET_SETTING")
    );
    std::fs::remove_file(&switches).unwrap();

    // Installed by a Mash whose plugin differed.
    write(&installed.join("version"), "another build");
    let (plugin, connection, action) = inspect();
    assert_eq!(plugin, [State::Outdated]);
    assert_eq!(connection, Connection::McpOnly);
    assert_eq!(action.as_deref(), Some(REPAIR));
    assert!(!plugin_current(&environment));

    // A script one hook runs is gone, then the hook definitions.
    bundle::write(Kind::Antigravity, &installed).unwrap();
    std::fs::remove_file(installed.join("hooks/prompt_recall.py")).unwrap();
    let report = collect(Some(&environment), &[Agent::Antigravity], &[]);
    let client = &report.clients[0];
    assert_eq!(states(client, Component::Plugin), [State::Missing]);
    assert_eq!(
        states(client, Component::Hooks),
        [State::Present, State::Missing, State::Present]
    );
    bundle::write(Kind::Antigravity, &installed).unwrap();
    write(&installed.join("hooks.json"), r#"{"mash":{"Stop":[]}}"#);
    let report = collect(Some(&environment), &[Agent::Antigravity], &[]);
    assert_eq!(
        states(&report.clients[0], Component::Hooks),
        [State::Missing; 3]
    );
    write(&installed.join("hooks.json"), "not json");
    let report = collect(Some(&environment), &[Agent::Antigravity], &[]);
    assert_eq!(
        states(&report.clients[0], Component::Hooks),
        [State::Invalid]
    );
}

#[cfg(unix)]
#[test]
fn installation_antigravity_without_the_plugin_is_mcp_only_and_repaired_by_init() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    // The folder Mash wrote is not what Antigravity loads: only its own
    // copy counts.
    bundle::write(Kind::Antigravity, &environment.antigravity_bundle).unwrap();
    let path = mcp_path(&environment);
    write(&path, &registered("/bin/true", false));
    let report = collect(Some(&environment), &[], &[]);
    let client = &report.clients[LAST];
    assert!(client.expected);
    assert_eq!(states(client, Component::Plugin), [State::Missing]);
    assert_eq!(states(client, Component::Hooks), Vec::new());
    assert_eq!(states(client, Component::Mcp), [State::Present]);
    let summary = &report.summary.clients[LAST];
    assert_eq!(summary.connection, Connection::McpOnly);
    assert_eq!(summary.missing, [Component::Plugin]);
    let action = summary.next_action.as_deref().unwrap();
    assert!(action.contains("Run `mash init`"), "{action}");
    assert!(!action.contains("marketplace"), "{action}");
    assert_eq!(report.summary.next_action.as_deref(), Some("mash init"));
    assert_eq!(connection(&environment), (true, false));
    assert!(!plugin_current(&environment));

    // The plugin alone, after `agy mcp remove mash` left an empty object:
    // recorded by `mash init`, so the missing registration is reported
    // with the command that adds it.
    write(&path, r#"{"mcpServers":{}}"#);
    bundle::write(Kind::Antigravity, &installed(&environment)).unwrap();
    let report = collect(Some(&environment), &[], &[Agent::Antigravity]);
    let client = &report.clients[LAST];
    assert_eq!(client.expectation, Expectation::Recorded);
    assert_eq!(states(client, Component::Mcp), [State::Missing]);
    let remedy = client
        .findings
        .iter()
        .find(|finding| finding.component == Component::Mcp)
        .and_then(|finding| finding.remediation.clone())
        .unwrap();
    assert!(remedy.contains("agy mcp add mash -- "), "{remedy}");
    assert_eq!(report.summary.clients[LAST].connection, Connection::None);
    assert_eq!(connection(&environment), (false, true));
}

#[cfg(unix)]
#[test]
fn installation_antigravity_registration_is_judged_against_this_binary() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    let path = mcp_path(&environment);
    let registration = || clients::registration(&environment, Agent::Antigravity);
    assert_eq!(registration(), Registration::Unknown);
    write(&path, r#"{"mcpServers":null}"#);
    assert_eq!(registration(), Registration::Unknown);
    write(&path, &registered("/old/mash", false));
    assert_eq!(
        registration(),
        Registration::Stale {
            command: "/old/mash".into()
        }
    );
    // A missing executable is named with agy's own remove and add commands.
    let report = collect(Some(&environment), &[], &[]);
    let finding = report.clients[LAST]
        .findings
        .iter()
        .find(|finding| finding.component == Component::Mcp)
        .unwrap();
    assert_eq!(finding.state, State::Missing);
    let remedy = finding.remediation.as_deref().unwrap();
    assert!(
        remedy.contains("agy mcp remove mash && agy mcp add mash -- "),
        "{remedy}"
    );

    let current = std::env::current_exe().unwrap();
    write(&path, &registered(&current.to_string_lossy(), false));
    assert_eq!(registration(), Registration::Current);
    // `agy mcp disable mash`, a server added by URL, and one with no command.
    let mcp = |environment: &Environment| {
        states(
            &collect(Some(environment), &[Agent::Antigravity], &[]).clients[0],
            Component::Mcp,
        )
    };
    write(&path, &registered("/bin/true", true));
    assert_eq!(mcp(&environment), [State::Disabled]);
    write(
        &path,
        r#"{"mcpServers":{"mash":{"url":"https://example.test/mcp","disabled":false}}}"#,
    );
    assert_eq!(registration(), Registration::Unknown);
    assert_eq!(mcp(&environment), [State::Unverified]);
    write(&path, r#"{"mcpServers":{"mash":{"args":["mcp"]}}}"#);
    assert_eq!(mcp(&environment), [State::Invalid]);
}

#[test]
fn installation_antigravity_malformed_settings_and_a_missing_cli_are_findings() {
    let root = tempfile::tempdir().unwrap();
    let mut environment = environment(root.path());
    let path = mcp_path(&environment);
    write(&path, "{\"mcpServers\": SECRET_OTHER_SERVER");
    let report = collect(Some(&environment), &[Agent::Antigravity], &[]);
    let client = &report.clients[0];
    assert_eq!(states(client, Component::Configuration), [State::Invalid]);
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("SECRET_OTHER_SERVER")
    );
    assert_eq!(connection(&environment), (false, false));
    assert!(server(&environment).is_none());

    // The Antigravity app or IDE without the CLI: its settings are there,
    // and the repair is to install the CLI, named as people know it.
    std::fs::remove_file(&path).unwrap();
    environment.path = std::ffi::OsString::new();
    let report = collect(Some(&environment), &[], &[]);
    let client = report
        .clients
        .iter()
        .find(|client| client.agent == Agent::Antigravity)
        .unwrap();
    assert!(client.data_directory_found && client.cli_path.is_none());
    assert!(!client.expected);
    let advice = client
        .findings
        .iter()
        .find(|finding| finding.state == State::NotConfigured)
        .and_then(|finding| finding.remediation.as_deref())
        .unwrap();
    assert!(
        advice.contains("Install the Antigravity CLI and make `agy` available on PATH"),
        "{advice}"
    );
}

// The tests that need the system's Python and a program to register are
// Unix only, and so is what only they use.
#[cfg(unix)]
use super::super::Connection;
use super::super::{Agent, Expectation, Registration, clients, collect};
use super::*;

/// The index of Cursor among every agent's clients.
const LAST: usize = 5;

/// An environment with no agent CLI at all: Cursor needs none.
fn environment(root: &Path) -> Environment {
    Environment {
        home: root.to_path_buf(),
        codex: root.join(".codex"),
        claude: root.join(".claude"),
        copilot: root.join(".copilot"),
        opencode: root.join(".config").join("opencode"),
        bundle: root.join(".mash").join("plugin").join("opencode"),
        antigravity: root.join(".gemini").join("config"),
        antigravity_bundle: root.join(".mash").join("plugin").join("antigravity"),
        cursor: root.join(".cursor"),
        cursor_bundle: root.join(".mash").join("plugin").join("cursor"),
        cwd: root.join("project"),
        // The hook scripts need a Python; the system's is found here on Unix.
        path: std::ffi::OsString::from("/usr/bin:/bin"),
    }
}

#[cfg(unix)]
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

/// `mcp.json` as `mash init` leaves it, beside someone else's server whose
/// shape Mash does not model.
#[cfg(unix)]
fn registered(command: &str) -> String {
    serde_json::json!({"mcpServers": {
        "other": {"command": "SECRET_OTHER_SERVER", "args": [1, 2], "env": {"N": 3}},
        "mash": {"type": "stdio", "command": command, "args": ["mcp"]},
    }})
    .to_string()
}

#[test]
fn installation_cursor_without_mash_is_optional_and_needs_no_cli() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    // No directory, no CLI: nothing to say and nothing to install.
    let report = collect(Some(&environment), &[], &[]);
    let client = &report.clients[LAST];
    assert_eq!(client.agent, Agent::Cursor);
    assert!(!client.expected && !client.data_directory_found);
    assert_eq!(report.summary.attention, 0, "{report:?}");
    assert_eq!(connection(&environment), (false, false));
    assert_eq!(
        clients::registration(&environment, Agent::Cursor),
        Registration::Unknown
    );

    // Cursor's directory alone is enough for `mash init` to connect it.
    std::fs::create_dir_all(&environment.cursor).unwrap();
    let report = collect(Some(&environment), &[], &[]);
    let client = &report.clients[LAST];
    assert!(client.data_directory_found && client.cli_path.is_none());
    let advice = client
        .findings
        .iter()
        .find(|finding| finding.state == State::NotConfigured)
        .and_then(|finding| finding.remediation.as_deref());
    assert_eq!(advice, Some("Run `mash init` and select this agent."));

    // Named, it is expected, and the repair is `mash init`, never a CLI.
    let report = collect(Some(&environment), &[Agent::Cursor], &[]);
    let client = &report.clients[0];
    assert_eq!(client.expectation, Expectation::Named);
    assert_eq!(states(client, Component::Plugin), [State::Missing]);
    assert_eq!(states(client, Component::Mcp), [State::Missing]);
    let text = serde_json::to_string(&report).unwrap();
    assert!(!text.contains("on PATH"), "{text}");
    assert!(!text.contains("Install the"), "{text}");
    let action = report.summary.next_action.as_deref().unwrap();
    assert!(action.contains("mash init"), "{action}");
    // Recorded by `mash init` and then lost, it says the same.
    let report = collect(Some(&environment), &[], &[Agent::Cursor]);
    let missing = report.clients[LAST]
        .findings
        .iter()
        .find(|finding| finding.component == Component::Mcp)
        .unwrap();
    assert_eq!(
        missing.remediation.as_deref(),
        Some("Run `mash init`, then restart the agent.")
    );
}

#[cfg(unix)]
#[test]
fn installation_complete_cursor_setup_has_no_attention_findings() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    let places = places(&environment);
    assert_eq!(places.mcp, root.path().join(".cursor/mcp.json"));
    assert_eq!(
        places.plugin,
        root.path().join(".cursor/plugins/local/mash")
    );
    bundle::write(Kind::Cursor, &places.plugin).unwrap();
    write(&places.mcp, &registered("/bin/true"));
    // Unnamed, Cursor is expected because its own files name Mash.
    let report = collect(Some(&environment), &[], &[]);
    assert_eq!(report.summary.attention, 0, "{report:?}");
    assert_eq!(report.summary.unverified, 0, "{report:?}");
    let client = &report.clients[LAST];
    assert!(client.expected && client.expectation == Expectation::Configured);
    assert!(client.cli_path.is_none() && client.launch.is_some());
    assert_eq!(states(client, Component::Plugin), [State::Present]);
    assert_eq!(states(client, Component::Skill), [State::Present]);
    assert_eq!(states(client, Component::Hooks), [State::Present; 2]);
    assert_eq!(states(client, Component::Mcp), [State::Present]);
    assert_eq!(report.summary.clients[LAST].connection, Connection::Full);
    // The approved list cannot be read, so the entry says how to approve.
    let server = client
        .findings
        .iter()
        .find(|finding| finding.component == Component::Mcp)
        .unwrap();
    assert!(
        server.message.contains("cursor-agent mcp enable mash")
            && server.message.contains("Cursor's settings"),
        "{}",
        server.message
    );
    // Another server in the same file is neither parsed nor reported.
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("SECRET_OTHER_SERVER")
    );
    assert_eq!(connection(&environment), (true, true));
    assert_eq!(
        clients::edited_files(&environment, Agent::Cursor),
        [
            places.mcp.clone(),
            places.plugin.clone(),
            environment.cursor_bundle.clone()
        ]
    );
}

#[cfg(unix)]
#[test]
fn installation_cursor_plugin_copy_stale_incomplete_or_missing_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    let places = places(&environment);
    bundle::write(Kind::Cursor, &places.plugin).unwrap();
    write(&places.mcp, &registered("/bin/true"));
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

    // A copy another build wrote.
    let marker = places.plugin.join("version");
    let current = std::fs::read_to_string(&marker).unwrap();
    write(&marker, "another build");
    let (plugin, connection, action) = inspect();
    assert_eq!(plugin, [State::Outdated]);
    assert_eq!(connection, Connection::McpOnly);
    assert_eq!(action.as_deref(), Some(REPAIR));
    write(&marker, &current);

    // A hook script lost from a current copy, then the definitions.
    std::fs::remove_file(places.plugin.join("hooks/file_context.py")).unwrap();
    let report = collect(Some(&environment), &[], &[]);
    let client = &report.clients[LAST];
    assert_eq!(states(client, Component::Plugin), [State::Missing]);
    assert_eq!(
        states(client, Component::Hooks),
        [State::Present, State::Missing]
    );
    write(&places.plugin.join("hooks/hooks.json"), "{ not json");
    let report = collect(Some(&environment), &[], &[]);
    assert_eq!(
        states(&report.clients[LAST], Component::Hooks),
        [State::Invalid]
    );

    // No copy at all: the server still works, and `mash init` writes one.
    std::fs::remove_dir_all(&places.plugin).unwrap();
    let (plugin, connection, action) = inspect();
    assert_eq!(plugin, [State::Missing]);
    assert_eq!(connection, Connection::McpOnly);
    assert!(action.unwrap().contains("Run `mash init`"));
    assert_eq!(super::connection(&environment), (true, false));
}

#[cfg(unix)]
#[test]
fn installation_cursor_server_that_runs_nothing_or_a_broken_file_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let environment = environment(root.path());
    let places = places(&environment);
    bundle::write(Kind::Cursor, &places.plugin).unwrap();

    // An entry whose executable is gone is replaced by `mash init`.
    write(&places.mcp, &registered("/gone/mash"));
    assert_eq!(
        clients::registration(&environment, Agent::Cursor),
        Registration::Stale {
            command: "/gone/mash".to_owned()
        }
    );
    let report = collect(Some(&environment), &[], &[]);
    let finding = report.clients[LAST]
        .findings
        .iter()
        .find(|finding| finding.component == Component::Mcp)
        .unwrap();
    assert_eq!(finding.state, State::Missing);
    assert_eq!(
        finding.remediation.as_deref(),
        Some("Run `mash init`, which replaces the entry, then restart the agent.")
    );
    assert_eq!(report.summary.clients[LAST].connection, Connection::None);

    // A file that does not parse is named, and nothing is read from it.
    write(&places.mcp, "{\"mcpServers\": {\"mash\": ");
    let report = collect(Some(&environment), &[], &[]);
    let client = &report.clients[LAST];
    assert_eq!(states(client, Component::Configuration), [State::Invalid]);
    assert_eq!(states(client, Component::Mcp), [State::Missing]);
    assert_eq!(server(&environment).map(|server| server.command), None);
    assert_eq!(super::connection(&environment), (false, true));

    // An emptied `mcpServers`, as removal leaves it, is simply no server.
    write(&places.mcp, "{\n  \"mcpServers\": {}\n}\n");
    let report = collect(Some(&environment), &[], &[]);
    assert_eq!(
        states(&report.clients[LAST], Component::Configuration),
        Vec::<State>::new()
    );
}

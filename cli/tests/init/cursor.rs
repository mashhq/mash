//! `mash init` with Cursor, the one agent whose own files Mash writes: its
//! CLI registers no MCP server and installs no plugin. Mash merges its
//! `mash` server into `~/.cursor/mcp.json`, copies its plugin folder to
//! `~/.cursor/plugins/local/mash`, and uses the CLI, when there is one, only
//! to approve the server.
use super::*;

/// A stand-in `cursor-agent` that logs each call with its working
/// directory and fails while `cursor-fails` exists in the home, as the real
/// one does when signed out with a locked keychain.
const CURSOR_AGENT: &str = r#"#!/bin/sh
echo "cursor-agent $*" >> "$HOME/calls.log"
pwd >> "$HOME/cursor-cwd.log"
[ -e "$HOME/cursor-fails" ] && { echo "keychain is locked" >&2; exit 1; }
exit 0
"#;

/// The fixture's home with a stand-in Cursor CLI on PATH.
fn fixture() -> (tempfile::TempDir, Vec<(&'static str, String)>) {
    use std::os::unix::fs::PermissionsExt;
    let (root, env) = super::fixture(false);
    let script = root.path().join("bin/cursor-agent");
    std::fs::write(&script, CURSOR_AGENT).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (root, env)
}

fn cursor_calls(home: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(home.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("cursor-agent "))
        .map(str::to_owned)
        .collect()
}

fn outcome(value: &Value) -> &Value {
    value["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["agent"] == "cursor")
        .unwrap_or_else(|| panic!("{value}"))
}

const STATUS: [&str; 4] = ["status", "--installation", "--agent", "cursor"];

#[test]
fn init_writes_cursors_two_entries_and_has_its_cli_approve_the_server() {
    let (root, env) = fixture();
    let home = root.path();
    let bundle = home.join(".mash/plugin/cursor");
    let mcp = home.join(".cursor/mcp.json");
    let installed = home.join(".cursor/plugins/local/mash");

    let value = init(&env, &["--no-index"]);
    let agent = outcome(&value);
    assert_eq!(agent["mcp"]["state"], "done", "{value}");
    assert_eq!(agent["plugin"]["state"], "done", "{value}");
    assert_eq!(
        agent["files"],
        serde_json::json!([mcp, installed, bundle]),
        "{value}"
    );
    // There is no command that undoes either: `undo` names the entries.
    assert_eq!(
        agent["undo"],
        serde_json::json!([
            "Delete the \"mash\" entry under \"mcpServers\" in ~/.cursor/mcp.json",
            "Delete the folder ~/.cursor/plugins/local/mash"
        ]),
        "{value}"
    );
    assert!(agent.get("note").is_none(), "{value}");
    assert_eq!(
        value["config"]["recorded_agents"],
        serde_json::json!(["claude-code", "codex", "cursor"])
    );

    // The file holds this binary as a stdio server, with `mcp` last.
    let text = std::fs::read_to_string(&mcp).unwrap();
    let file: Value = serde_json::from_str(&text).unwrap();
    let server = &file["mcpServers"]["mash"];
    assert_eq!(server["type"], "stdio", "{text}");
    let binary = assert_cmd::cargo::cargo_bin("mash");
    assert_eq!(server["command"], serde_json::json!(binary), "{text}");
    assert_eq!(server["args"], serde_json::json!(["mcp"]), "{text}");

    // The only thing asked of the CLI is to approve the server, once, from
    // the home directory.
    assert_eq!(cursor_calls(home), ["cursor-agent mcp enable mash"]);
    let directories = std::fs::read_to_string(home.join("cursor-cwd.log")).unwrap();
    let resolved = std::fs::canonicalize(home).unwrap();
    assert_eq!(std::path::Path::new(directories.trim()), resolved);

    // The folder is a plugin as Cursor reads one, and Cursor's copy is the
    // same: a manifest, hook definitions, the scripts they run and the
    // renamed skills, with no MCP server of its own and no prompt hook.
    for file in [
        ".cursor-plugin/plugin.json",
        "hooks/hooks.json",
        "version",
        "hooks/python.sh",
        "hooks/session_start.py",
        "hooks/file_context.py",
        "skills/mash-history/SKILL.md",
        "skills/mash-save-memory/SKILL.md",
    ] {
        assert!(bundle.join(file).is_file(), "{file}");
        assert_eq!(
            std::fs::read(bundle.join(file)).unwrap(),
            std::fs::read(installed.join(file)).unwrap(),
            "{file}"
        );
    }
    assert!(!installed.join("mcp.json").exists());
    assert!(!installed.join("hooks/prompt_recall.py").exists());

    // A rerun finds both, writes nothing in Cursor's directory and asks the
    // CLI nothing; Mash's own folder is still rewritten.
    std::fs::remove_file(bundle.join("hooks/hooks.json")).unwrap();
    let before = std::fs::metadata(&mcp).unwrap().modified().unwrap();
    let again = init(&env, &["--no-index"]);
    let agent = outcome(&again);
    assert_eq!(agent["mcp"]["state"], "already-present", "{again}");
    assert_eq!(agent["plugin"]["state"], "already-present", "{again}");
    assert_eq!(cursor_calls(home).len(), 1);
    assert_eq!(std::fs::read_to_string(&mcp).unwrap(), text);
    assert_eq!(std::fs::metadata(&mcp).unwrap().modified().unwrap(), before);
    assert!(bundle.join("hooks/hooks.json").is_file());

    let (code, report, _) = mash(&env, &STATUS);
    assert_eq!(code, 0, "{report}");
    let client = &report["summary"]["clients"][0];
    assert_eq!(client["agent"], "cursor", "{report}");
    assert_eq!(client["connection"], "full", "{report}");
    assert_eq!(client["attention"], 0, "{report}");
    // Status says how the server is approved.
    assert!(
        report["clients"][0]["findings"]
            .to_string()
            .contains("cursor-agent mcp enable mash"),
        "{report}"
    );

    // Cursor is never run headless to backfill memory.
    let backfill = ["--no-agents", "--backfill-memory", "cursor"];
    let (code, _, error) = mash(
        &env,
        &[&["init", "--yes", "--no-index"], &backfill[..]].concat(),
    );
    assert_ne!(code, 0);
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains("Cursor"), "{error}");
    assert_eq!(cursor_calls(home).len(), 1);
}

#[test]
fn init_connects_cursor_found_by_its_directory_without_any_cli() {
    // No `cursor-agent` and no `cursor` on PATH: nothing of Cursor's on this
    // machine, so nothing is written.
    let (root, env) = super::fixture(false);
    let home = root.path();
    let value = init(&env, &["--no-index"]);
    let agents = value["agents"].as_array().unwrap();
    assert!(
        agents.iter().all(|agent| agent["agent"] != "cursor"),
        "{value}"
    );
    assert!(!home.join(".cursor").exists());

    // Cursor's own directory is enough: both entries are written, and the
    // approval is left to the person, as a note and a next step.
    std::fs::create_dir(home.join(".cursor")).unwrap();
    let value = init(&env, &["--no-index"]);
    let agent = outcome(&value);
    assert_eq!(agent["mcp"]["state"], "done", "{value}");
    assert_eq!(agent["plugin"]["state"], "done", "{value}");
    let note = agent["note"].as_str().unwrap();
    assert!(note.contains("cursor-agent mcp enable mash"), "{note}");
    assert!(note.contains("Cursor's settings"), "{note}");
    assert!(value["next"].to_string().contains(note), "{value}");
    assert!(home.join(".cursor/mcp.json").is_file());
    assert!(
        home.join(".cursor/plugins/local/mash/hooks/hooks.json")
            .is_file()
    );
    assert_eq!(cursor_calls(home), Vec::<String>::new());
    // Without a CLI, nothing about Cursor needs attention either.
    let (code, report, _) = mash(&env, &STATUS);
    assert_eq!(code, 0, "{report}");
    assert_eq!(report["summary"]["clients"][0]["connection"], "full");
    assert!(!report.to_string().contains("on PATH"), "{report}");

    // The editor's `cursor` command, with no directory yet, counts too.
    let (root, env) = super::fixture(false);
    let home = root.path();
    let editor = home.join("bin/cursor");
    std::fs::write(&editor, "#!/bin/sh\necho ran > \"$HOME/editor-ran\"\n").unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let value = init(&env, &["--no-index"]);
    assert_eq!(outcome(&value)["mcp"]["state"], "done", "{value}");
    assert!(home.join(".cursor/mcp.json").is_file());
    // The editor's command is never run.
    assert!(!home.join("editor-ran").exists());
}

#[test]
fn init_keeps_the_rest_of_cursors_mcp_file_and_replaces_a_stale_entry() {
    let (root, env) = fixture();
    let home = root.path();
    let mcp = home.join(".cursor/mcp.json");
    std::fs::create_dir_all(mcp.parent().unwrap()).unwrap();
    // Someone else's server and a key Mash knows nothing about, beside an
    // entry that runs a Mash that is gone.
    let theirs = r#""other": { "command": "/bin/true", "args": [], "env": { "KEY": "kept" } }"#;
    let existing = format!(
        "{{\n  \"$schema\": \"https://example.test/schema.json\",\n  \"mcpServers\": {{\n    \"mash\": {{ \"command\": \"/old/mash\", \"args\": [\"mcp\"] }},\n    {theirs}\n  }},\n  \"unknown\": [1, 2.50]\n}}\n"
    );
    std::fs::write(&mcp, &existing).unwrap();

    let (code, report, _) = mash(&env, &STATUS);
    assert_eq!(code, 1, "{report}");
    let action = report["summary"]["clients"][0]["next_action"]
        .as_str()
        .unwrap();
    assert!(action.contains("Run `mash init`"), "{report}");

    // The CLI failing to approve is a note, not a failed connection.
    std::fs::write(home.join("cursor-fails"), "").unwrap();
    let value = init(&env, &["--no-index"]);
    let agent = outcome(&value);
    assert_eq!(agent["mcp"]["state"], "replaced", "{value}");
    assert_eq!(agent["mcp"]["stale"], "/old/mash", "{value}");
    assert_eq!(agent["plugin"]["state"], "done", "{value}");
    let note = agent["note"].as_str().unwrap();
    assert!(note.contains("keychain is locked"), "{note}");
    assert!(note.contains("cursor-agent mcp enable mash"), "{note}");
    assert!(value["next"].to_string().contains("keychain is locked"));
    assert_eq!(cursor_calls(home), ["cursor-agent mcp enable mash"]);
    assert!(
        value["config"]["recorded_agents"]
            .to_string()
            .contains("cursor"),
        "{value}"
    );

    let text = std::fs::read_to_string(&mcp).unwrap();
    for kept in [
        theirs,
        "\"$schema\": \"https://example.test/schema.json\"",
        "\"unknown\": [1, 2.50]",
    ] {
        assert!(text.contains(kept), "{kept}\n{text}");
    }
    assert!(!text.contains("/old/mash"), "{text}");
    let file: Value = serde_json::from_str(&text).unwrap();
    let binary = assert_cmd::cargo::cargo_bin("mash");
    assert_eq!(
        file["mcpServers"]["mash"]["command"],
        serde_json::json!(binary)
    );

    // A stale copy of the plugin is replaced, and only that folder: a
    // neighbour in Cursor's local plugins is not touched.
    let local = home.join(".cursor/plugins/local");
    std::fs::create_dir_all(local.join("theirs")).unwrap();
    std::fs::write(local.join("theirs/SKILL.md"), "theirs").unwrap();
    std::fs::write(local.join("mash/version"), "another build").unwrap();
    std::fs::write(local.join("mash/retired.md"), "old").unwrap();
    let (code, report, _) = mash(&env, &STATUS);
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["summary"]["clients"][0]["connection"], "mcp-only");
    let repaired = init(&env, &["--no-index"]);
    let agent = outcome(&repaired);
    assert_eq!(agent["mcp"]["state"], "already-present", "{repaired}");
    assert_eq!(agent["plugin"]["state"], "done", "{repaired}");
    assert!(!local.join("mash/retired.md").exists());
    assert_eq!(
        std::fs::read_to_string(local.join("theirs/SKILL.md")).unwrap(),
        "theirs"
    );
    // The entry was already there, so the CLI was not asked again.
    assert_eq!(cursor_calls(home).len(), 1);

    // A copy that is gone is written afresh.
    std::fs::remove_dir_all(local.join("mash")).unwrap();
    let rewritten = init(&env, &["--no-index"]);
    assert_eq!(outcome(&rewritten)["plugin"]["state"], "done");
    assert!(local.join("mash/skills/mash-history/SKILL.md").is_file());
}

#[test]
fn init_never_writes_a_cursor_mcp_file_it_cannot_parse() {
    let (root, env) = fixture();
    let home = root.path();
    let mcp = home.join(".cursor/mcp.json");
    std::fs::create_dir_all(mcp.parent().unwrap()).unwrap();
    // A file someone is in the middle of editing.
    let broken =
        "{\n  \"mcpServers\": {\n    \"theirs\": { \"command\": \"/bin/true\" },\n  }\n}\n";
    std::fs::write(&mcp, broken).unwrap();

    let value = init(&env, &["--no-index"]);
    let agent = outcome(&value);
    assert_eq!(agent["mcp"]["state"], "failed", "{value}");
    let message = agent["mcp"]["message"].as_str().unwrap();
    assert!(message.contains("mcp.json"), "{message}");
    assert!(message.contains("left it as it is"), "{message}");
    assert_eq!(agent["mcp"]["command"], "mash init", "{value}");
    // The plugin does not depend on that file and is still written.
    assert_eq!(agent["plugin"]["state"], "done", "{value}");
    assert_eq!(std::fs::read_to_string(&mcp).unwrap(), broken);
    // Nothing was registered, so nothing is approved or recorded.
    assert_eq!(cursor_calls(home), Vec::<String>::new());
    assert!(
        !value["config"]["recorded_agents"]
            .to_string()
            .contains("cursor"),
        "{value}"
    );
    assert!(
        value["next"]
            .to_string()
            .contains("cursor: the Mash MCP server was not registered"),
        "{value}"
    );
    let names: Vec<_> = std::fs::read_dir(mcp.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name != "plugins")
        .collect();
    assert_eq!(names, ["mcp.json"]);

    // Once repaired, the next run adds the entry.
    std::fs::write(&mcp, broken.replace("},\n  }", "}\n  }")).unwrap();
    let value = init(&env, &["--no-index"]);
    assert_eq!(outcome(&value)["mcp"]["state"], "done", "{value}");
    let text = std::fs::read_to_string(&mcp).unwrap();
    assert!(text.contains("\"theirs\": { \"command\": \"/bin/true\" }"));
}

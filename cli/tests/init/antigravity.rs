//! `mash init` with Antigravity: its `agy` CLI adds or updates the
//! registration and copies the plugin folder Mash writes into its own
//! plugins directory. It has remove commands, and no command that reads.
use super::*;

/// A stand-in `agy` that does what agy 1.5.19 does under `~/.gemini/config`:
/// `mcp add` adds or updates `mcp_config.json`, and `plugin install` copies
/// the folder to `plugins/mash`, replacing an earlier copy. It logs each
/// call with its working directory, and fails while `agy-fails` exists in
/// the home.
const AGY: &str = r#"#!/usr/bin/env python3
import json, os, shutil, sys
home = os.environ["HOME"]
with open(os.path.join(home, "calls.log"), "a") as log:
    log.write("agy " + " ".join(sys.argv[1:]) + "\n")
with open(os.path.join(home, "agy-cwd.log"), "a") as log:
    log.write(os.getcwd() + "\n")
if os.path.exists(os.path.join(home, "agy-fails")):
    sys.stderr.write("agy is broken\n")
    sys.exit(1)
directory = os.path.join(home, ".gemini", "config")
os.makedirs(directory, exist_ok=True)
path = os.path.join(directory, "mcp_config.json")
config = json.load(open(path)) if os.path.exists(path) else {"mcpServers": {}}
if sys.argv[1:5] == ["mcp", "add", "mash", "--"]:
    entry = {"args": sys.argv[6:], "command": sys.argv[5], "disabled": False}
    config["mcpServers"]["mash"] = entry
    json.dump(config, open(path, "w"), indent=2)
elif sys.argv[1:3] == ["plugin", "install"]:
    target = os.path.join(directory, "plugins", "mash")
    shutil.rmtree(target, ignore_errors=True)
    shutil.copytree(sys.argv[3], target)
else:
    sys.exit(2)
"#;

fn fixture() -> (tempfile::TempDir, Vec<(&'static str, String)>) {
    use std::os::unix::fs::PermissionsExt;
    let (root, env) = super::fixture(false);
    let script = root.path().join("bin/agy");
    std::fs::write(&script, AGY).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (root, env)
}

fn agy_calls(home: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(home.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("agy "))
        .map(str::to_owned)
        .collect()
}

const STATUS: [&str; 4] = ["status", "--installation", "--agent", "antigravity"];

#[test]
fn init_connects_antigravity_through_agy_and_has_it_install_the_plugin() {
    let (root, env) = fixture();
    let home = root.path();
    let bundle = home.join(".mash/plugin/antigravity");
    let settings = home.join(".gemini/config");
    let installed = settings.join("plugins/mash");

    let value = init(&env, &["--no-index"]);
    let outcome = &value["agents"][2];
    assert_eq!(outcome["agent"], "antigravity", "{value}");
    assert_eq!(outcome["mcp"]["state"], "done", "{value}");
    assert_eq!(outcome["plugin"]["state"], "done", "{value}");
    assert_eq!(
        outcome["files"],
        serde_json::json!([
            settings.join("mcp_config.json"),
            settings.join("plugins"),
            bundle
        ]),
        "{value}"
    );
    // Both are undone with agy's own commands.
    assert_eq!(
        outcome["undo"],
        serde_json::json!(["agy mcp remove mash", "agy plugin uninstall mash"]),
        "{value}"
    );
    assert!(!value["next"].to_string().contains("by hand"), "{value}");
    assert_eq!(
        value["config"]["recorded_agents"],
        serde_json::json!(["claude-code", "codex", "antigravity"])
    );

    // Two calls, neither asking what is registered: there is no `mcp get`.
    let calls = agy_calls(home);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(
        calls[0].starts_with("agy mcp add mash -- ") && calls[0].ends_with(" mcp"),
        "{calls:?}"
    );
    assert_eq!(calls[1], format!("agy plugin install {}", bundle.display()));
    // Both ran from the home directory, not from where `mash` was started.
    let directories = std::fs::read_to_string(home.join("agy-cwd.log")).unwrap();
    let resolved = std::fs::canonicalize(home).unwrap();
    assert!(
        directories
            .lines()
            .all(|line| std::path::Path::new(line) == resolved),
        "{directories}"
    );

    // The folder is a plugin as Antigravity reads one: a manifest, hook
    // definitions at its root, the scripts they run and the renamed skills,
    // with no MCP server of its own.
    for file in [
        ".antigravity-plugin/plugin.json",
        "hooks.json",
        "version",
        "hooks/python.sh",
        "hooks/session_start.py",
        "hooks/prompt_recall.py",
        "skills/mash-history/SKILL.md",
        "skills/mash-save-memory/SKILL.md",
    ] {
        assert!(bundle.join(file).is_file(), "{file}");
        assert!(installed.join(file).is_file(), "{file}");
    }
    assert!(!bundle.join("mcp_config.json").exists());
    assert!(bundle.join("hooks/file_context.py").is_file());
    let note = std::fs::read_to_string(bundle.join("skills/mash-save-memory/SKILL.md")).unwrap();
    assert!(note.contains("\nname: mash-save-memory\n"), "{note}");

    // A rerun reads the registration and the installed copy, asks `agy`
    // nothing, and still rewrites Mash's own folder.
    std::fs::remove_file(bundle.join("hooks.json")).unwrap();
    let again = init(&env, &["--no-index"]);
    let outcome = &again["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "already-present", "{again}");
    assert_eq!(outcome["plugin"]["state"], "already-present", "{again}");
    assert_eq!(agy_calls(home).len(), 2);
    assert!(bundle.join("hooks.json").is_file());

    let (_, report, _) = mash(&env, &STATUS);
    let client = &report["summary"]["clients"][0];
    assert_eq!(client["agent"], "antigravity", "{report}");
    assert_eq!(client["connection"], "full", "{report}");
    assert_eq!(client["attention"], 0, "{report}");
    assert_eq!(report["clients"][0]["expectation"], "named", "{report}");
}

#[test]
fn init_leaves_a_disabled_antigravity_plugin_and_replaces_a_stale_copy() {
    let (root, env) = fixture();
    let home = root.path();
    let settings = home.join(".gemini/config");
    let installed = settings.join("plugins/mash");
    init(&env, &["--no-index"]);
    assert_eq!(agy_calls(home).len(), 2);

    // `agy plugin disable mash` records the switch in config.json. It is
    // reported with the command that undoes it, and `mash init` leaves the
    // person's choice alone.
    let switches = settings.join("config.json");
    std::fs::write(&switches, r#"{"plugins":{"mash":{"enabled":false}}}"#).unwrap();
    let (code, report, _) = mash(&env, &STATUS);
    assert_eq!(code, 1, "{report}");
    let disabled = report["clients"][0]["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["state"] == "disabled")
        .unwrap();
    assert_eq!(disabled["component"], "plugin", "{report}");
    assert_eq!(disabled["path"], serde_json::json!(switches), "{report}");
    let remedy = disabled["remediation"].as_str().unwrap();
    assert!(remedy.contains("agy plugin enable mash"), "{report}");
    init(&env, &["--no-index"]);
    assert_eq!(agy_calls(home).len(), 2);
    std::fs::write(&switches, r#"{"plugins":{"mash":{"enabled":true}}}"#).unwrap();

    // A copy another build installed is reported, and `mash init` has `agy`
    // install this one over it.
    std::fs::write(installed.join("version"), "another build").unwrap();
    let (code, report, _) = mash(&env, &STATUS);
    assert_eq!(code, 1, "{report}");
    let client = &report["summary"]["clients"][0];
    assert_eq!(client["connection"], "mcp-only", "{report}");
    let action = client["next_action"].as_str().unwrap();
    assert!(action.contains("`mash init`"), "{report}");
    let repaired = init(&env, &["--no-index"]);
    assert_eq!(repaired["agents"][2]["mcp"]["state"], "already-present");
    assert_eq!(
        repaired["agents"][2]["plugin"]["state"], "done",
        "{repaired}"
    );
    let calls = agy_calls(home);
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert!(calls[2].starts_with("agy plugin install "), "{calls:?}");
    let (_, report, _) = mash(&env, &STATUS);
    let client = &report["summary"]["clients"][0];
    assert_eq!(client["connection"], "full", "{report}");

    // Antigravity is never run headless to backfill memory.
    let before = agy_calls(home);
    let backfill = ["--no-agents", "--backfill-memory", "antigravity"];
    let (code, _, error) = mash(
        &env,
        &[&["init", "--yes", "--no-index"], &backfill[..]].concat(),
    );
    assert_ne!(code, 0);
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains("Antigravity"), "{error}");
    assert_eq!(agy_calls(home), before);
}

#[test]
fn init_replaces_a_stale_antigravity_registration_by_adding_again() {
    let (root, env) = fixture();
    let home = root.path();
    // A registration that runs a binary that is gone, beside someone
    // else's server.
    let config = home.join(".gemini/config/mcp_config.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let existing = serde_json::json!({"mcpServers": {
        "mash": {"args": ["mcp"], "command": "/old/mash", "disabled": false},
        "other": {"args": [], "command": "/bin/true", "disabled": false},
    }});
    std::fs::write(&config, existing.to_string()).unwrap();

    // While `agy` fails, the stale registration is named with the one
    // command that replaces it, and `init` exits 1.
    std::fs::write(home.join("agy-fails"), "").unwrap();
    let (code, value, _) = mash(&env, &["init", "--yes", "--no-index"]);
    assert_eq!(code, 1, "{value}");
    let outcome = &value["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "stale", "{value}");
    assert_eq!(outcome["mcp"]["stale"], "/old/mash", "{value}");
    let command = outcome["mcp"]["command"].as_str().unwrap();
    assert!(command.contains("agy mcp add mash -- "), "{command}");
    assert!(!command.contains("remove"), "{command}");
    assert_eq!(outcome["plugin"]["state"], "failed", "{value}");
    assert_eq!(outcome["plugin"]["message"], "agy is broken", "{value}");
    let retry = outcome["plugin"]["command"].as_str().unwrap();
    assert!(retry.contains("agy plugin install "), "{retry}");

    std::fs::remove_file(home.join("agy-fails")).unwrap();
    let value = init(&env, &["--no-index"]);
    let outcome = &value["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "replaced", "{value}");
    assert_eq!(outcome["mcp"]["stale"], "/old/mash", "{value}");
    assert_eq!(outcome["plugin"]["state"], "done", "{value}");
    // One more `mcp add` replaced it: nothing was removed first.
    let calls = agy_calls(home);
    let adds = calls.iter().filter(|call| call.contains(" mcp add "));
    assert_eq!(adds.count(), 2, "{calls:?}");
    assert!(
        calls.iter().all(|call| !call.contains("remove")),
        "{calls:?}"
    );
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(
        text.contains("\"other\"") && !text.contains("/old/mash"),
        "{text}"
    );
    let again = init(&env, &["--no-index"]);
    let outcome = &again["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "already-present", "{again}");
    assert_eq!(outcome["plugin"]["state"], "already-present", "{again}");
}

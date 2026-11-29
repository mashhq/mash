//! `mash init` with `OpenCode`: its CLI adds the registration and the plugin
//! folder to its own config, and has no command that reads or removes them.
use super::*;

/// A stand-in `opencode` that does what the real one's `mcp add` and
/// `plugin -g` do to the global config: it creates `opencode.jsonc` when
/// there is no config, otherwise edits the file that exists, and adding
/// again replaces. It logs each call with its working directory, and fails
/// while `opencode-fails` exists in the home.
const OPENCODE: &str = r#"#!/usr/bin/env python3
import json, os, sys
home = os.environ["HOME"]
with open(os.path.join(home, "calls.log"), "a") as log:
    log.write("opencode " + " ".join(sys.argv[1:]) + "\n")
with open(os.path.join(home, "opencode-cwd.log"), "a") as log:
    log.write(os.getcwd() + "\n")
if os.path.exists(os.path.join(home, "opencode-fails")):
    sys.stderr.write("opencode is broken\n")
    sys.exit(1)
directory = os.path.join(os.environ["XDG_CONFIG_HOME"], "opencode")
os.makedirs(directory, exist_ok=True)
path = os.path.join(directory, "opencode.json")
if not os.path.exists(path):
    path = os.path.join(directory, "opencode.jsonc")
state = os.path.join(home, "opencode-state.json")
config = json.load(open(state)) if os.path.exists(state) else {}
if sys.argv[1:5] == ["mcp", "add", "mash", "--"]:
    config.setdefault("mcp", {})["mash"] = {"type": "local", "command": sys.argv[5:]}
elif sys.argv[1:3] == ["plugin", "-g"]:
    plugins = config.setdefault("plugin", [])
    if sys.argv[3] not in plugins:
        plugins.append(sys.argv[3])
else:
    sys.exit(2)
json.dump(config, open(state, "w"))
body = json.dumps(config, indent=2)
# The comments and the trailing comma a person may have left in the file.
open(path, "w").write("// OpenCode's config\n" + body[:-2] + ",\n  /* theirs */ \"theme\": \"system\",\n}\n")
"#;

fn fixture() -> (tempfile::TempDir, Vec<(&'static str, String)>) {
    use std::os::unix::fs::PermissionsExt;
    let (root, env) = super::fixture(false);
    let script = root.path().join("bin/opencode");
    std::fs::write(&script, OPENCODE).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (root, env)
}

fn opencode_calls(home: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(home.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.starts_with("opencode "))
        .map(str::to_owned)
        .collect()
}

const STATUS: [&str; 4] = ["status", "--installation", "--agent", "opencode"];

#[test]
fn init_connects_opencode_through_its_own_cli_and_writes_its_plugin_folder() {
    let (root, env) = fixture();
    let home = root.path();
    let bundle = home.join(".mash/plugin/opencode");
    let config = home.join(".config/opencode/opencode.jsonc");

    let value = init(&env, &["--no-index"]);
    let outcome = &value["agents"][2];
    assert_eq!(outcome["agent"], "opencode", "{value}");
    assert_eq!(outcome["mcp"]["state"], "done", "{value}");
    assert_eq!(outcome["plugin"]["state"], "done", "{value}");
    assert_eq!(
        outcome["files"],
        serde_json::json!([config, bundle]),
        "{value}"
    );
    // OpenCode has no remove commands, so `undo` names the entries instead.
    for (step, entry) in [(0, "\"mcp\""), (1, "\"plugin\"")] {
        let undo = outcome["undo"][step].as_str().unwrap();
        assert!(
            undo.starts_with("Delete ") && undo.contains(entry),
            "{undo}"
        );
        assert!(undo.contains("opencode.json"), "{undo}");
    }
    assert!(
        value["next"]
            .to_string()
            .contains("says what to delete by hand"),
        "{value}"
    );
    assert_eq!(
        value["config"]["recorded_agents"],
        serde_json::json!(["claude-code", "codex", "opencode"])
    );

    // Two calls, neither asking what is registered: there is no `mcp get`.
    let calls = opencode_calls(home);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(
        calls[0].starts_with("opencode mcp add mash -- ") && calls[0].ends_with(" mcp"),
        "{calls:?}"
    );
    assert_eq!(calls[1], format!("opencode plugin -g {}", bundle.display()));
    // Both ran from the home directory, not from where `mash` was started.
    let directories = std::fs::read_to_string(home.join("opencode-cwd.log")).unwrap();
    let resolved = std::fs::canonicalize(home).unwrap();
    assert!(
        directories
            .lines()
            .all(|line| std::path::Path::new(line) == resolved),
        "{directories}"
    );

    // The folder holds the module, the scripts and the renamed skills.
    for file in [
        "package.json",
        "index.js",
        "version",
        "hooks/python.sh",
        "hooks/session_start.py",
        "skills/mash-history/SKILL.md",
        "skills/mash-note/SKILL.md",
    ] {
        assert!(bundle.join(file).is_file(), "{file}");
    }
    let note = std::fs::read_to_string(bundle.join("skills/mash-note/SKILL.md")).unwrap();
    assert!(note.contains("\nname: mash-note\n"), "{note}");
    assert!(!bundle.join("skills/note").exists());

    // A rerun finds both in OpenCode's config (comments and all), asks
    // OpenCode nothing, and still rewrites the folder.
    std::fs::remove_file(bundle.join("index.js")).unwrap();
    let again = init(&env, &["--no-index"]);
    let outcome = &again["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "already-present", "{again}");
    assert_eq!(outcome["plugin"]["state"], "already-present", "{again}");
    assert_eq!(opencode_calls(home).len(), 2);
    assert!(bundle.join("index.js").is_file());

    let (_, report, _) = mash(&env, &STATUS);
    let client = &report["summary"]["clients"][0];
    assert_eq!(client["agent"], "opencode", "{report}");
    assert_eq!(client["connection"], "full", "{report}");
    assert_eq!(client["attention"], 0, "{report}");
    assert_eq!(report["clients"][0]["expectation"], "named", "{report}");

    // A folder another build wrote is reported, and `mash init` repairs it.
    std::fs::write(bundle.join("version"), "another build").unwrap();
    let (code, report, _) = mash(&env, &STATUS);
    assert_eq!(code, 1, "{report}");
    let client = &report["summary"]["clients"][0];
    assert_eq!(client["connection"], "mcp-only", "{report}");
    let action = client["next_action"].as_str().unwrap();
    assert!(action.contains("`mash init`"), "{report}");
    init(&env, &["--no-index"]);
    let (_, report, _) = mash(&env, &STATUS);
    let client = &report["summary"]["clients"][0];
    assert_eq!(client["connection"], "full", "{report}");

    // OpenCode is never run headless to backfill memory.
    let before = opencode_calls(home);
    let backfill = ["--no-agents", "--backfill-memory", "opencode"];
    let (code, _, error) = mash(
        &env,
        &[&["init", "--yes", "--no-index"], &backfill[..]].concat(),
    );
    assert_ne!(code, 0);
    let message = error["error"]["message"].as_str().unwrap();
    assert!(message.contains("OpenCode"), "{error}");
    assert_eq!(opencode_calls(home), before);
}

#[test]
fn init_replaces_a_stale_opencode_registration_by_adding_again() {
    let (root, env) = fixture();
    let home = root.path();
    // An existing `opencode.json`, with comments, whose registration runs a
    // binary that is gone and whose plugin list names something else.
    let config = home.join(".config/opencode/opencode.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let existing = serde_json::json!({
        "mcp": {"mash": {"type": "local", "command": ["/old/mash", "mcp"]}},
        "plugin": ["opencode-other-plugin"],
    });
    std::fs::write(&config, format!("// mine\n{existing} /* end */\n")).unwrap();
    std::fs::write(home.join("opencode-state.json"), existing.to_string()).unwrap();

    // While OpenCode fails, the stale registration is named with the one
    // command that replaces it, and `init` exits 1.
    std::fs::write(home.join("opencode-fails"), "").unwrap();
    let (code, value, _) = mash(&env, &["init", "--yes", "--no-index"]);
    assert_eq!(code, 1, "{value}");
    let outcome = &value["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "stale", "{value}");
    assert_eq!(outcome["mcp"]["stale"], "/old/mash", "{value}");
    let command = outcome["mcp"]["command"].as_str().unwrap();
    assert!(command.contains("opencode mcp add mash -- "), "{command}");
    assert!(!command.contains("remove"), "{command}");
    assert_eq!(outcome["plugin"]["state"], "failed", "{value}");
    assert_eq!(
        outcome["plugin"]["message"], "opencode is broken",
        "{value}"
    );
    assert_eq!(outcome["files"][0], serde_json::json!(config), "{value}");

    std::fs::remove_file(home.join("opencode-fails")).unwrap();
    let value = init(&env, &["--no-index"]);
    let outcome = &value["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "replaced", "{value}");
    assert_eq!(outcome["mcp"]["stale"], "/old/mash", "{value}");
    assert_eq!(outcome["plugin"]["state"], "done", "{value}");
    // One more `mcp add` replaced it: nothing was removed first.
    let calls = opencode_calls(home);
    let adds = calls.iter().filter(|call| call.contains(" mcp add "));
    assert_eq!(adds.count(), 2, "{calls:?}");
    assert!(
        calls.iter().all(|call| !call.contains("remove")),
        "{calls:?}"
    );
    // The file that existed is the one OpenCode edited; no `.jsonc` appeared.
    assert!(!config.with_extension("jsonc").exists());
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.contains("opencode-other-plugin"), "{text}");
    let again = init(&env, &["--no-index"]);
    let outcome = &again["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "already-present", "{again}");
    assert_eq!(outcome["plugin"]["state"], "already-present", "{again}");
}

//! `mash init` with `OpenCode`: its CLI adds the registration to its own
//! config and installs Mash's package, and has no command that reads them.
use super::*;

/// A stand-in `opencode` that does what the real one's `mcp add --global`
/// and `plugin add` do to the global config: it creates `opencode.json` when
/// there is no config, otherwise edits the file that exists, and adding
/// again replaces. It logs each call with its working directory, fails
/// while `opencode-fails` exists in the home, and answers as `OpenCode` 1
/// while `opencode-one` does.
const OPENCODE: &str = r#"#!/usr/bin/env python3
import json, os, sys
home = os.environ["HOME"]
with open(os.path.join(home, "calls.log"), "a") as log:
    log.write("opencode " + " ".join(sys.argv[1:]) + "\n")
with open(os.path.join(home, "opencode-cwd.log"), "a") as log:
    log.write(os.getcwd() + "\n")
if sys.argv[1:] == ["--version"]:
    one = os.path.exists(os.path.join(home, "opencode-one"))
    print("1.18.10" if one else "opencode v2.4.1")
    sys.exit(0)
if os.path.exists(os.path.join(home, "opencode-fails")):
    sys.stderr.write("opencode is broken\n")
    sys.exit(1)
directory = os.path.join(os.environ["XDG_CONFIG_HOME"], "opencode")
os.makedirs(directory, exist_ok=True)
path = os.path.join(directory, "opencode.jsonc")
if not os.path.exists(path):
    path = os.path.join(directory, "opencode.json")
state = os.path.join(home, "opencode-state.json")
config = json.load(open(state)) if os.path.exists(state) else {}
if sys.argv[1:6] == ["mcp", "add", "--global", "mash", "--"]:
    servers = config.setdefault("mcp", {}).setdefault("servers", {})
    config["mcp"].pop("mash", None)
    servers["mash"] = {"type": "local", "command": sys.argv[6:]}
elif sys.argv[1:5] == ["mcp", "add", "mash", "--"]:
    config.setdefault("mcp", {})["mash"] = {"type": "local", "command": sys.argv[5:]}
elif sys.argv[1:3] == ["plugin", "add"]:
    plugins = config.setdefault("plugins", [])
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
fn init_connects_opencode_through_its_own_cli_and_writes_the_folder_its_package_reads() {
    let (root, env) = fixture();
    let home = root.path();
    let bundle = home.join(".mash/plugin/opencode");
    let config = home.join(".config/opencode/opencode.json");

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
    // OpenCode has no command that removes a server, so `undo` names the
    // entry; the package is removed by the source `plugin list` shows.
    let undo = outcome["undo"][0].as_str().unwrap();
    assert!(
        undo.starts_with("Delete ") && undo.contains("\"servers\""),
        "{undo}"
    );
    assert!(undo.contains("opencode.json"), "{undo}");
    let undo = outcome["undo"][1].as_str().unwrap();
    assert!(undo.contains("opencode plugin remove"), "{undo}");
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

    // Its version, then two calls, neither asking what is registered: there
    // is no `mcp get`. The package comes from the default marketplace.
    let calls = opencode_calls(home);
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(calls[0], "opencode --version");
    assert!(
        calls[1].starts_with("opencode mcp add --global mash -- ") && calls[1].ends_with(" mcp"),
        "{calls:?}"
    );
    assert_eq!(
        calls[2],
        "opencode plugin add github:mashhq/mash#main::path:plugins/mash/opencode"
    );
    // Both ran from the home directory, not from where `mash` was started.
    let directories = std::fs::read_to_string(home.join("opencode-cwd.log")).unwrap();
    let resolved = std::fs::canonicalize(home).unwrap();
    assert!(
        directories
            .lines()
            .all(|line| std::path::Path::new(line) == resolved),
        "{directories}"
    );

    // The folder holds the scripts and the renamed skills, not the package.
    assert!(!bundle.join("index.js").exists());
    for file in [
        "version",
        "hooks/python.sh",
        "hooks/session_start.py",
        "skills/mash-history/SKILL.md",
        "skills/mash-save-memory/SKILL.md",
    ] {
        assert!(bundle.join(file).is_file(), "{file}");
    }
    let note = std::fs::read_to_string(bundle.join("skills/mash-save-memory/SKILL.md")).unwrap();
    assert!(note.contains("\nname: mash-save-memory\n"), "{note}");
    assert!(!bundle.join("skills/save-memory").exists());

    // A rerun finds both in OpenCode's config (comments and all), asks
    // OpenCode only its version, and still rewrites the folder.
    std::fs::remove_file(bundle.join("hooks/python.sh")).unwrap();
    let again = init(&env, &["--no-index"]);
    let outcome = &again["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "already-present", "{again}");
    assert_eq!(outcome["plugin"]["state"], "already-present", "{again}");
    let calls = opencode_calls(home);
    assert_eq!(calls.len(), 4, "{calls:?}");
    assert_eq!(calls[3], "opencode --version");
    assert!(bundle.join("hooks/python.sh").is_file());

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
        "plugins": ["opencode-other-plugin"],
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
    assert!(
        command.contains("opencode mcp add --global mash -- "),
        "{command}"
    );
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

#[test]
fn init_on_opencode_1_registers_the_server_and_says_the_plugin_needs_2() {
    let (root, env) = fixture();
    let home = root.path();
    std::fs::write(home.join("opencode-one"), "").unwrap();
    let value = init(&env, &["--no-index"]);
    let outcome = &value["agents"][2];
    assert_eq!(outcome["mcp"]["state"], "done", "{value}");
    assert_eq!(outcome["plugin"]["state"], "failed", "{value}");
    let message = outcome["plugin"]["message"].as_str().unwrap();
    assert!(message.contains("OpenCode 2 or later"), "{message}");
    // That version's own command, and no attempt at a plugin.
    let calls = opencode_calls(home);
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert!(
        calls[1].starts_with("opencode mcp add mash -- "),
        "{calls:?}"
    );
    assert!(!home.join(".mash/plugin/opencode").exists());
}

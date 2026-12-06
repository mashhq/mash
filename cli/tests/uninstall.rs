//! `mash uninstall` against a redirected home. Unix only: Windows resolves
//! Mash's directories through the Known Folders API, not HOME.
#![cfg(unix)]

use super::*;

/// A home where Mash is set up and three agents are connected, with stand-in
/// agent CLIs that log their calls. `plugin` is the exit status of their
/// plugin commands.
fn fixture(plugin: i32) -> (tempfile::TempDir, Vec<(&'static str, String)>) {
    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let mash = home.join(".mash");
    std::fs::create_dir_all(mash.join("models/embedding")).unwrap();
    std::fs::create_dir_all(mash.join("ingestion/pending")).unwrap();
    for (name, text) in [
        // A configuration that no longer loads must not block removing it.
        (".mash/config.toml", "not = [valid"),
        (".mash/ingestion/state.json", "index"),
        (".mash/ingestion/pending/upload.json", "log"),
        (".mash/models/embedding/model.onnx", "model"),
        (".mash/node.env", "MASH_NODE_TOKEN=secret\n"),
        (
            ".claude.json",
            r#"{"mcpServers":{"mash":{"command":"mash","args":["mcp"]}}}"#,
        ),
        (
            ".claude/plugins/installed_plugins.json",
            r#"{"plugins":{"mash@mash":[{"scope":"user","installPath":"/plugins/mash"}]}}"#,
        ),
        (
            ".codex/config.toml",
            "[mcp_servers.mash]\ncommand = \"mash\"\nargs = [\"mcp\"]\n\n[plugins.\"mash@mash\"]\nenabled = true\n",
        ),
        (
            ".copilot/mcp-config.json",
            r#"{"mcpServers":{"mash":{"tools":["*"],"type":"local","command":"mash","args":["mcp"]}}}"#,
        ),
        (
            ".copilot/config.json",
            "// This file is managed automatically.\n{\"installedPlugins\":[{\"name\":\"mash\",\"marketplace\":\"mash\",\"cache_path\":\"/plugins/mash\",\"enabled\":true}]}\n",
        ),
        (".claude/projects/p/chat.jsonl", "the agent's own history"),
    ] {
        let path = home.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let bin = home.join("bin");
    std::fs::create_dir(&bin).unwrap();
    for agent in ["claude", "codex", "copilot"] {
        use std::os::unix::fs::PermissionsExt;
        let script = bin.join(agent);
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\necho \"{agent} $*\" >> '{}'\n[ \"$1\" = plugin ] && {{ echo offline >&2; exit {plugin}; }}\nexit 0\n",
                home.join("calls.log").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let env = vec![
        ("HOME", home.display().to_string()),
        (
            "XDG_CONFIG_HOME",
            home.join(".config").display().to_string(),
        ),
        ("PATH", format!("{}:/usr/bin:/bin", bin.display())),
    ];
    (root, env)
}

fn uninstall(env: &[(&str, String)], arguments: &[&str]) -> (Option<i32>, Value) {
    let output = Command::cargo_bin("mash")
        .unwrap()
        .arg("uninstall")
        .args(arguments)
        .env_clear()
        .envs(env.iter().map(|(key, value)| (*key, value.as_str())))
        .output()
        .unwrap();
    let value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
    (output.status.code(), value)
}

#[test]
fn uninstall_plans_first_then_removes_what_mash_created() {
    let (root, env) = fixture(0);
    let home = root.path();

    let (code, plan) = uninstall(&env, &[]);
    assert_eq!(code, Some(0), "{plan}");
    assert_eq!(plan["applied"], false);
    let contents: Vec<_> = plan["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["content"].as_str().unwrap(),
                item["outcome"]["state"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        contents,
        [
            ("models", "planned"),
            ("configuration", "planned"),
            ("client-state", "planned"),
            ("tokens", "planned")
        ],
        "{plan}"
    );
    assert_eq!(plan["paths"][2]["bytes"], 8, "{plan}");
    assert_eq!(plan["agents"][0]["agent"], "claude-code");
    assert_eq!(
        plan["agents"][1]["plugin"]["command"],
        "codex plugin remove mash@mash"
    );
    assert_eq!(plan["agents"][2]["agent"], "copilot");
    assert_eq!(
        plan["agents"][2]["mcp"]["command"],
        "copilot mcp remove mash"
    );
    assert!(
        plan["next"][0]
            .as_str()
            .unwrap()
            .contains("`mash uninstall --yes`"),
        "{plan}"
    );
    assert!(plan["kept"].as_array().unwrap().iter().any(|entry| {
        entry["reason"]
            .as_str()
            .unwrap()
            .contains("volumes of your container runtime")
    }));
    // A plan changes nothing and asks the agents nothing.
    assert!(home.join(".mash/ingestion/state.json").exists());
    assert!(!home.join("calls.log").exists());

    let (code, done) = uninstall(&env, &["--yes"]);
    assert_eq!(code, Some(0), "{done}");
    assert_eq!(done["applied"], true);
    assert!(!home.join(".mash").exists(), "{done}");
    let calls = std::fs::read_to_string(home.join("calls.log")).unwrap();
    for command in [
        "claude mcp remove --scope user mash",
        "claude plugin uninstall mash@mash",
        "codex mcp remove mash",
        "codex plugin remove mash@mash",
        "copilot mcp remove mash",
        "copilot plugin uninstall mash@mash",
    ] {
        assert!(calls.lines().any(|line| line == command), "{calls}");
    }
    // The agents' own histories were only ever read.
    assert!(home.join(".claude/projects/p/chat.jsonl").exists());
    assert!(
        done["next"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .as_str()
            .unwrap()
            .contains("still installed"),
        "{done}"
    );
}

#[test]
fn uninstall_exits_1_and_preserves_retry_guidance_when_an_agent_step_fails() {
    let (root, env) = fixture(1);
    let home = root.path();
    let (code, plan) = uninstall(&env, &[]);
    assert_eq!(code, Some(0), "{plan}");
    assert_eq!(plan["applied"], false);
    assert_eq!(
        plan["next"][0],
        "Nothing was changed. Run `mash uninstall --yes` to remove what is listed."
    );
    let (code, done) = uninstall(&env, &["--yes"]);
    assert_eq!(code, Some(1), "{done}");
    assert_eq!(done["agents"][0]["mcp"]["outcome"]["state"], "removed");
    assert_eq!(done["agents"][0]["plugin"]["outcome"]["state"], "failed");
    assert_eq!(done["agents"][0]["plugin"]["outcome"]["message"], "offline");
    assert!(!home.join(".mash").exists());
    assert!(
        done["next"][0]
            .as_str()
            .unwrap()
            .contains("`mash uninstall --yes`"),
        "{done}"
    );
}

#[test]
fn uninstall_uses_client_state_beside_an_explicit_configuration() {
    let (root, env) = fixture(1);
    let alternate = root.path().join("alternate installation");
    std::fs::create_dir_all(alternate.join("ingestion")).unwrap();
    let config = alternate.join("config.toml");
    std::fs::write(&config, "version=1\nproviders={}\n").unwrap();
    std::fs::write(alternate.join("ingestion/state.json"), "pending").unwrap();
    std::fs::write(alternate.join("usage.sqlite3"), "owned log").unwrap();
    std::fs::write(alternate.join("notes.txt"), "keep").unwrap();
    let path = config.to_str().unwrap();

    let (code, plan) = uninstall(&env, &["--config", path]);
    assert_eq!(code, Some(0), "{plan}");
    assert!(
        plan["paths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["path"] == alternate.join("ingestion").to_str().unwrap() }),
        "{plan}"
    );
    assert_eq!(
        plan["next"][0],
        "Nothing was changed. Add `--yes` to the command you just ran to remove what is listed."
    );
    assert!(config.exists());

    let (code, done) = uninstall(&env, &["--config", path, "--yes"]);
    assert_eq!(code, Some(1), "{done}");
    assert!(
        done["next"][0]
            .as_str()
            .unwrap()
            .contains("rerun the command with the same paths and options")
    );
    assert!(!config.exists());
    assert!(!alternate.join("ingestion").exists());
    assert!(!alternate.join("usage.sqlite3").exists());
    assert_eq!(
        std::fs::read_to_string(alternate.join("notes.txt")).unwrap(),
        "keep"
    );
    assert!(root.path().join(".mash/config.toml").exists());
    assert!(root.path().join(".mash/ingestion/state.json").exists());
}

#[test]
fn uninstall_disconnects_github_copilot_through_its_own_cli() {
    let (root, env) = fixture(0);
    let home = root.path();
    // Copilot's settings alone, read past the `//` header of its config.json.
    std::fs::remove_file(home.join(".claude.json")).unwrap();
    std::fs::remove_dir_all(home.join(".claude/plugins")).unwrap();
    std::fs::remove_dir_all(home.join(".codex")).unwrap();
    let (code, plan) = uninstall(&env, &[]);
    assert_eq!(code, Some(0), "{plan}");
    let expected = serde_json::json!({
        "agent": "copilot",
        "mcp": {"command": "copilot mcp remove mash", "outcome": {"state": "planned"}},
        "plugin": {"command": "copilot plugin uninstall mash@mash", "outcome": {"state": "planned"}},
    });
    assert_eq!(plan["agents"], serde_json::json!([expected]), "{plan}");
    assert!(!home.join("calls.log").exists());

    let (code, done) = uninstall(&env, &["--yes"]);
    assert_eq!(code, Some(0), "{done}");
    assert_eq!(done["agents"][0]["mcp"]["outcome"]["state"], "removed");
    assert_eq!(done["agents"][0]["plugin"]["outcome"]["state"], "removed");
    assert_eq!(
        std::fs::read_to_string(home.join("calls.log")).unwrap(),
        "copilot mcp remove mash\ncopilot plugin uninstall mash@mash\n"
    );
    // Mash never edits Copilot's own files; its CLI does.
    assert!(home.join(".copilot/config.json").exists());
}

#[test]
fn uninstall_names_the_opencode_entries_it_cannot_remove() {
    let (root, env) = fixture(0);
    let home = root.path();
    // OpenCode alone, connected as `mash init` leaves it.
    std::fs::remove_file(home.join(".claude.json")).unwrap();
    std::fs::remove_dir_all(home.join(".claude/plugins")).unwrap();
    std::fs::remove_dir_all(home.join(".codex")).unwrap();
    std::fs::remove_dir_all(home.join(".copilot")).unwrap();
    let bundle = home.join(".mash/plugin/opencode");
    std::fs::create_dir_all(&bundle).unwrap();
    std::fs::write(bundle.join("version"), "a build").unwrap();
    let config = home.join(".config/opencode/opencode.jsonc");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let text = format!(
        "{{\n  // OpenCode's own file\n  \"mcp\": {{ \"servers\": {{ \"mash\": {{ \"type\": \"local\", \"command\": [\"mash\", \"mcp\"], }} }} }},\n  \"plugins\": [{}],\n}}\n",
        serde_json::json!("github:mashhq/mash#main::path:plugins/mash/opencode")
    );
    std::fs::write(&config, &text).unwrap();
    // A stand-in that would log any call: there is none to make.
    let script = home.join("bin/opencode");
    std::fs::copy(home.join("bin/copilot"), &script).unwrap();

    let (code, plan) = uninstall(&env, &[]);
    assert_eq!(code, Some(0), "{plan}");
    let agent = &plan["agents"][0];
    assert_eq!(agent["agent"], "opencode", "{plan}");
    for (step, entry) in [("mcp", "\"mcp\""), ("plugin", "opencode plugin remove")] {
        assert_eq!(agent[step]["outcome"]["state"], "by-hand", "{plan}");
        assert!(agent[step].get("command").is_none(), "{plan}");
        let instruction = agent[step]["by_hand"].as_str().unwrap();
        assert!(instruction.contains(entry), "{instruction}");
    }
    assert!(
        plan["paths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["content"] == "agent-plugin" && item["outcome"]["state"] == "planned"),
        "{plan}"
    );

    // Mash removes the folder it wrote and leaves OpenCode's file alone;
    // the two entries stay named, and that is not a failed step.
    let (code, done) = uninstall(&env, &["--yes"]);
    assert_eq!(code, Some(0), "{done}");
    assert_eq!(done["agents"][0]["mcp"]["outcome"]["state"], "by-hand");
    assert_eq!(done["agents"][0]["plugin"]["outcome"]["state"], "by-hand");
    assert!(!bundle.exists());
    assert!(!home.join(".mash").exists(), "{done}");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), text);
    assert!(!home.join("calls.log").exists());
}

#[test]
fn uninstall_disconnects_antigravity_through_agy() {
    let (root, env) = fixture(0);
    let home = root.path();
    // Antigravity alone, connected as `mash init` leaves it.
    std::fs::remove_file(home.join(".claude.json")).unwrap();
    std::fs::remove_dir_all(home.join(".claude/plugins")).unwrap();
    std::fs::remove_dir_all(home.join(".codex")).unwrap();
    std::fs::remove_dir_all(home.join(".copilot")).unwrap();
    let bundle = home.join(".mash/plugin/antigravity");
    let settings = home.join(".gemini/config");
    let installed = settings.join("plugins/mash");
    for folder in [&bundle, &installed] {
        std::fs::create_dir_all(folder.join(".antigravity-plugin")).unwrap();
        std::fs::write(
            folder.join(".antigravity-plugin/plugin.json"),
            r#"{"name":"mash"}"#,
        )
        .unwrap();
    }
    let registration =
        r#"{"mcpServers":{"mash":{"args":["mcp"],"command":"mash","disabled":false}}}"#;
    std::fs::write(settings.join("mcp_config.json"), registration).unwrap();
    std::fs::copy(home.join("bin/copilot"), home.join("bin/agy")).unwrap();

    let (code, plan) = uninstall(&env, &[]);
    assert_eq!(code, Some(0), "{plan}");
    let expected = serde_json::json!({
        "agent": "antigravity",
        "mcp": {"command": "agy mcp remove mash", "outcome": {"state": "planned"}},
        "plugin": {"command": "agy plugin uninstall mash", "outcome": {"state": "planned"}},
    });
    assert_eq!(plan["agents"], serde_json::json!([expected]), "{plan}");
    assert!(!home.join("calls.log").exists());

    let (code, done) = uninstall(&env, &["--yes"]);
    assert_eq!(code, Some(0), "{done}");
    assert_eq!(done["agents"][0]["mcp"]["outcome"]["state"], "removed");
    assert_eq!(done["agents"][0]["plugin"]["outcome"]["state"], "removed");
    // The stand-in logs under Copilot's name; what matters is the arguments.
    assert_eq!(
        std::fs::read_to_string(home.join("calls.log")).unwrap(),
        "copilot mcp remove mash\ncopilot plugin uninstall mash\n"
    );
    // Mash removes the folder it wrote; Antigravity's own files are left to
    // its CLI.
    assert!(!bundle.exists());
    assert!(!home.join(".mash").exists(), "{done}");
    assert!(installed.exists());
    assert_eq!(
        std::fs::read_to_string(settings.join("mcp_config.json")).unwrap(),
        registration
    );
}

#[test]
fn uninstall_deletes_the_two_entries_mash_wrote_for_cursor() {
    let (root, env) = fixture(0);
    let home = root.path();
    // Cursor alone, connected as `mash init` leaves it, with no Cursor CLI.
    std::fs::remove_file(home.join(".claude.json")).unwrap();
    std::fs::remove_dir_all(home.join(".claude/plugins")).unwrap();
    std::fs::remove_dir_all(home.join(".codex")).unwrap();
    std::fs::remove_dir_all(home.join(".copilot")).unwrap();
    let bundle = home.join(".mash/plugin/cursor");
    let local = home.join(".cursor/plugins/local");
    let installed = local.join("mash");
    for folder in [&bundle, &installed, &local.join("theirs")] {
        std::fs::create_dir_all(folder.join(".cursor-plugin")).unwrap();
        std::fs::write(
            folder.join(".cursor-plugin/plugin.json"),
            r#"{"name":"mash"}"#,
        )
        .unwrap();
    }
    let mcp = home.join(".cursor/mcp.json");
    let theirs = r#""other": { "command": "/bin/true", "env": { "KEY": "kept" } }"#;
    let registration = format!(
        "{{\n  \"mcpServers\": {{\n    {theirs},\n    \"mash\": {{ \"type\": \"stdio\", \"command\": \"mash\", \"args\": [\"mcp\"] }}\n  }},\n  \"unknown\": true\n}}\n"
    );
    std::fs::write(&mcp, &registration).unwrap();

    // The plan names both entries and changes nothing.
    let (code, plan) = uninstall(&env, &[]);
    assert_eq!(code, Some(0), "{plan}");
    let expected = serde_json::json!({
        "agent": "cursor",
        "mcp": {
            "by_mash": "Delete the \"mash\" entry under \"mcpServers\" in ~/.cursor/mcp.json",
            "outcome": {"state": "planned"},
        },
        "plugin": {
            "by_mash": "Delete the folder ~/.cursor/plugins/local/mash",
            "outcome": {"state": "planned"},
        },
    });
    assert_eq!(plan["agents"], serde_json::json!([expected]), "{plan}");
    assert_eq!(std::fs::read_to_string(&mcp).unwrap(), registration);
    assert!(installed.exists());

    let (code, done) = uninstall(&env, &["--yes"]);
    assert_eq!(code, Some(0), "{done}");
    assert_eq!(done["agents"][0]["mcp"]["outcome"]["state"], "removed");
    assert_eq!(done["agents"][0]["plugin"]["outcome"]["state"], "removed");
    // Only Mash's entry left the file, and only Mash's folder was deleted.
    let text = std::fs::read_to_string(&mcp).unwrap();
    assert!(!text.contains("mash"), "{text}");
    assert!(
        text.contains(theirs) && text.contains("\"unknown\": true"),
        "{text}"
    );
    assert!(!installed.exists());
    assert!(local.join("theirs/.cursor-plugin/plugin.json").is_file());
    assert!(!bundle.exists());
    assert!(!home.join(".mash").exists(), "{done}");
    // No agent CLI was involved.
    assert!(!home.join("calls.log").exists());

    // A second run finds nothing of Cursor's to remove.
    let (code, again) = uninstall(&env, &["--yes"]);
    assert_eq!(code, Some(0), "{again}");
    assert_eq!(again["agents"], serde_json::json!([]), "{again}");
}

#[test]
fn uninstall_leaves_a_cursor_mcp_file_it_cannot_parse_and_says_so() {
    let (root, env) = fixture(0);
    let home = root.path();
    std::fs::remove_file(home.join(".claude.json")).unwrap();
    std::fs::remove_dir_all(home.join(".claude/plugins")).unwrap();
    std::fs::remove_dir_all(home.join(".codex")).unwrap();
    std::fs::remove_dir_all(home.join(".copilot")).unwrap();
    let installed = home.join(".cursor/plugins/local/mash");
    std::fs::create_dir_all(&installed).unwrap();
    // The file broke after Mash was connected: there is no entry to find,
    // so only the plugin folder is listed, and the file stays as it is.
    let mcp = home.join(".cursor/mcp.json");
    let broken = "{\"mcpServers\": {\"mash\": {\"command\": \"mash\"},}}";
    std::fs::write(&mcp, broken).unwrap();
    let (code, done) = uninstall(&env, &["--yes"]);
    assert_eq!(code, Some(0), "{done}");
    assert!(done["agents"][0].get("mcp").is_none(), "{done}");
    assert_eq!(done["agents"][0]["plugin"]["outcome"]["state"], "removed");
    assert!(!installed.exists());
    assert_eq!(std::fs::read_to_string(&mcp).unwrap(), broken);
}

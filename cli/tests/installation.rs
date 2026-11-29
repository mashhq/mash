use super::*;

fn isolated(root: &Path) -> Command {
    let mut command = Command::cargo_bin("mash").unwrap();
    command
        .current_dir(root)
        .env("HOME", root)
        .env("CODEX_HOME", root.join(".codex"))
        .env("CLAUDE_CONFIG_DIR", root.join(".claude"))
        .env("COPILOT_HOME", root.join(".copilot"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_DATA_HOME", root.join("data"))
        .env_remove("MASH_TRACE");
    command
}

fn json(command: &mut Command) -> Value {
    let (code, value) = report(command);
    assert_eq!(code, 0, "{value}");
    value
}

// These status checks discover the agent CLI but never execute it.
fn agent_path(root: &Path, agent: &str) -> std::path::PathBuf {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let executable = bin.join(format!("{agent}{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&executable, "discovery-only test fixture").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    bin
}

/// The report and exit status; an expected agent that needs attention
/// exits 1 with the full report.
fn report(command: &mut Command) -> (i32, Value) {
    let output = command.output().unwrap();
    assert!(output.stderr.is_empty(), "{output:?}");
    // Help is plain text; these tests read it under a `help` key.
    let value = serde_json::from_slice(&output.stdout).unwrap_or_else(
        |_| serde_json::json!({ "help": String::from_utf8(output.stdout.clone()).unwrap() }),
    );
    (output.status.code().unwrap(), value)
}

#[test]
fn installation_help_warns_only_when_integration_is_incomplete() {
    let root = tempfile::tempdir().unwrap();
    let clean = json(isolated(root.path()).arg("--help"));
    assert!(
        !clean["help"]
            .as_str()
            .unwrap()
            .contains("Installation warning")
    );
    std::fs::create_dir(root.path().join(".codex")).unwrap();
    let unconfigured = json(isolated(root.path()).arg("--help"));
    assert_eq!(unconfigured["help"], clean["help"]);
    let report = json(isolated(root.path()).args(["status", "--installation"]));
    assert_eq!(report["summary"]["unconfigured"], 1);
    assert_eq!(report["summary"]["attention"], 0);
    assert!(
        report["summary"]["connection_note"]
            .as_str()
            .unwrap()
            .contains("optional for dashboard and terminal search")
    );
    std::fs::write(
        root.path().join(".codex/config.toml"),
        "[mcp_servers.mash]\ncommand = '/does/not/exist'\n",
    )
    .unwrap();
    for args in [vec!["--help"], vec!["help"], vec!["status", "--help"]] {
        let help = json(isolated(root.path()).args(args));
        assert!(
            help["help"]
                .as_str()
                .unwrap()
                .contains("Installation warning")
        );
        assert!(
            help["help"]
                .as_str()
                .unwrap()
                .contains("mash status --installation")
        );
    }
}

#[test]
fn installation_inspection_bypasses_broken_mash_resources_and_is_read_only() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("broken.toml");
    std::fs::write(&config, "not a valid configuration").unwrap();
    let db = root.path().join("missing-db");
    let models = root.path().join("missing-models");
    let (code, report) = report(
        isolated(root.path())
            .arg("--config")
            .arg(&config)
            .arg("--db")
            .arg(&db)
            .arg("--models-dir")
            .arg(&models)
            .args(["status", "--installation", "--agent", "codex"]),
    );
    assert_eq!(code, 1, "{report}");
    assert_eq!(report["clients"].as_array().unwrap().len(), 1);
    assert_eq!(report["summary"]["attention"], 3);
    assert!(report["resources"]["findings"].as_array().unwrap().iter().any(|finding| finding["component"] == "configuration" && finding["state"] == "invalid"));
    assert!(!db.exists());
    assert!(!models.exists());
    assert_eq!(
        std::fs::read_to_string(config).unwrap(),
        "not a valid configuration"
    );
}

#[test]
fn installation_reports_schema_mismatch_and_help_uses_selected_database() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("old.sqlite3");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection.execute_batch("PRAGMA user_version=45; CREATE TABLE retained(value TEXT); INSERT INTO retained VALUES('keep');").unwrap();
    drop(connection);
    let before = std::fs::read(&database).unwrap();
    let report = json(
        isolated(root.path())
            .arg("--db")
            .arg(&database)
            .args(["status", "--installation"]),
    );
    assert_eq!(report["resources"]["findings"][0]["state"], "outdated");
    assert!(
        report["resources"]["findings"][0]["message"]
            .as_str()
            .unwrap()
            .contains("45")
    );
    assert_eq!(report["summary"]["attention"], 1);
    assert!(report["resources"]["connectors"].is_null());
    for args in [vec!["--help"], vec!["help"], vec!["status", "--help"]] {
        let help = json(isolated(root.path()).arg("--db").arg(&database).args(args));
        assert!(
            help["help"]
                .as_str()
                .unwrap()
                .contains("local index is incompatible or unreadable"),
            "{help}"
        );
    }
    let help = json(
        isolated(root.path())
            .arg("--help")
            .arg("--db")
            .arg(&database),
    );
    assert!(
        help["help"]
            .as_str()
            .unwrap()
            .contains("local index is incompatible or unreadable")
    );
    assert_eq!(std::fs::read(&database).unwrap(), before);
    assert!(!root.path().join("old.views.sqlite3").exists());
}

#[test]
fn installation_detects_interrupted_upgrade_even_without_active_database() {
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("absent.sqlite3");
    let marker = root.path().join("absent.sqlite3.upgrade-in-progress");
    std::fs::create_dir(&marker).unwrap();
    std::fs::write(marker.join("backup"), "/retained/private-backup").unwrap();
    let report = json(
        isolated(root.path())
            .arg("--db")
            .arg(&database)
            .args(["status", "--installation"]),
    );
    assert_eq!(report["resources"]["findings"][0]["state"], "failed");
    assert_eq!(report["summary"]["attention"], 1);
    let help = json(
        isolated(root.path())
            .arg("--db")
            .arg(&database)
            .arg("--help"),
    );
    assert!(
        help["help"]
            .as_str()
            .unwrap()
            .contains("upgrade is unfinished")
    );
    assert!(!database.exists());
    assert!(marker.is_dir());
}

#[test]
fn installation_lists_provider_setup_without_claiming_missing_sources_are_connected() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("node.toml");
    let available = root.path().join("history");
    std::fs::create_dir(&available).unwrap();
    let missing = root.path().join("absent");
    std::fs::write(
        &config,
        format!(
            "version = 1\n[providers.codex]\nroots = [{}, {}]\n",
            toml::Value::String(available.to_string_lossy().into_owned()),
            toml::Value::String(missing.to_string_lossy().into_owned())
        ),
    )
    .unwrap();
    let report = json(
        isolated(root.path())
            .arg("--config")
            .arg(&config)
            .args(["status", "--installation"]),
    );
    let providers = report["resources"]["providers"].as_array().unwrap();
    assert_eq!(providers.len(), 6);
    let codex = providers
        .iter()
        .find(|provider| provider["provider"] == "codex")
        .unwrap();
    assert_eq!(codex["configured"], true);
    assert_eq!(codex["roots"][0]["state"], "present");
    assert_eq!(codex["roots"][1]["state"], "missing");
    assert_eq!(report["summary"]["attention"], 1);
    let help = json(
        isolated(root.path())
            .arg("--config")
            .arg(&config)
            .arg("--help"),
    );
    assert!(
        help["help"]
            .as_str()
            .unwrap()
            .contains("configured provider roots need attention")
    );
    assert!(codex["scan"].is_null());
    assert!(
        providers
            .iter()
            .filter(|provider| provider["provider"] != "codex")
            .all(|provider| provider["configured"] == false)
    );
    assert_eq!(
        report["resources"]["findings"][0]["state"],
        "not_configured"
    );
    assert!(!root.path().join("data").exists());
}

#[test]
fn installation_status_includes_summary_without_changing_search_readiness() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config.toml");
    std::fs::write(&config, "version = 1\nproviders = {}\n").unwrap();
    let mut command = isolated(root.path());
    command
        .arg("--config")
        .arg(&config)
        .arg("--db")
        .arg(root.path().join("db"))
        .arg("--models-dir")
        .arg(root.path().join("models"))
        .arg("status");
    let status = json(&mut command);
    assert_eq!(status["ready"], false);
    assert_eq!(status["installation"]["attention"], 0);
    assert_eq!(status["installation"]["next_action"], Value::Null);
    assert!(status["installation"].get("connection_note").is_none());

    std::fs::create_dir(root.path().join(".codex")).unwrap();
    let status = json(&mut command);
    assert_eq!(status["ready"], false);
    assert_eq!(status["installation"]["next_action"], Value::Null);
    assert!(status["installation"]["connection_note"].is_string());
}

#[test]
fn installation_names_the_repair_and_fails_for_a_required_agent_that_is_not_connected() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".codex")).unwrap();
    // Unconfigured agents are valid CLI-only use: nothing to do, exit 0.
    let unused = json(
        isolated(root.path())
            .env("PATH", root.path().join("missing-bin"))
            .args(["status", "--installation"]),
    );
    assert_eq!(unused["summary"]["clients"][0]["connection"], "none");
    assert_eq!(unused["summary"]["next_action"], Value::Null);
    let finding = |client: &Value| {
        client["findings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|finding| finding["state"] == "not_configured")
            .unwrap()["remediation"]
            .clone()
    };
    assert!(
        finding(&unused["clients"][0])
            .as_str()
            .unwrap()
            .contains("Install the codex CLI")
    );
    let available = json(
        isolated(root.path())
            .env("PATH", agent_path(root.path(), "codex"))
            .args(["status", "--installation"]),
    );
    assert_eq!(available["summary"]["next_action"], Value::Null);
    assert!(
        finding(&available["clients"][0])
            .as_str()
            .unwrap()
            .contains("Run `mash init`")
    );
    // Requiring the agent makes its missing integration a failure that names
    // `mash init` and the agent's own registration command.
    let (code, required) = report(
        isolated(root.path())
            .env("PATH", agent_path(root.path(), "codex"))
            .args(["status", "--installation", "--agent", "codex"]),
    );
    assert_eq!(code, 1, "{required}");
    // The named agent's repair comes first, even before a missing Qdrant.
    let next = required["summary"]["next_action"].as_str().unwrap();
    assert!(next.starts_with("codex: Run `mash init`"), "{next}");
    assert_eq!(
        required["summary"]["clients"][0]["next_action"].as_str(),
        next.strip_prefix("codex: ")
    );
    assert_eq!(required["summary"]["clients"][0]["connection"], "none");
    let findings = required["clients"][0]["findings"].as_array().unwrap();
    let mcp = findings
        .iter()
        .find(|finding| finding["component"] == "mcp")
        .unwrap();
    let remediation = mcp["remediation"].as_str().unwrap();
    assert!(remediation.contains("mash init"), "{remediation}");
    assert!(
        remediation.contains("codex mcp add mash -- "),
        "{remediation}"
    );
    assert_eq!(
        required["summary"]["clients"][0]["missing"],
        serde_json::json!(["plugin", "mcp"])
    );
}

#[test]
fn installation_probe_fails_for_missing_required_agent_integrations() {
    let root = tempfile::tempdir().unwrap();
    for agent in ["claude-code", "codex", "copilot", "opencode", "antigravity"] {
        let (code, value) = report(isolated(root.path()).args([
            "status",
            "--installation",
            "--agent",
            agent,
            "--probe",
        ]));
        assert_eq!(code, 1, "{agent}: {value}");
    }
}

#[test]
fn installation_distinguishes_agent_data_from_a_missing_cli() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".claude")).unwrap();
    let (code, value) = report(
        isolated(root.path())
            .env("PATH", root.path().join("no-cli"))
            .args(["status", "--installation", "--agent", "claude-code"]),
    );
    assert_eq!(code, 1);
    assert_eq!(value["clients"][0]["data_directory_found"], true);
    assert!(value["clients"][0]["cli_path"].is_null());
    assert!(value["clients"][0].get("detected").is_none());
    let action = value["summary"]["next_action"].as_str().unwrap();
    assert!(
        action.starts_with("claude-code: Install the claude CLI"),
        "{action}"
    );
    let (_, installed) = report(
        isolated(root.path())
            .env("PATH", agent_path(root.path(), "claude"))
            .args(["status", "--installation", "--agent", "claude-code"]),
    );
    assert!(installed["clients"][0]["cli_path"].is_string());
    let action = installed["summary"]["next_action"].as_str().unwrap();
    assert!(
        action.starts_with("claude-code: Run `mash init`"),
        "{action}"
    );
}

#[test]
fn installation_with_only_the_plugin_missing_names_the_plugin_command_not_init() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".codex")).unwrap();
    let executable = assert_cmd::cargo::cargo_bin!("mash").to_str().unwrap();
    std::fs::write(
        root.path().join(".codex/config.toml"),
        format!(
            "[mcp_servers.mash]\ncommand = {}\nargs = ['mcp']\n",
            toml::Value::String(executable.into())
        ),
    )
    .unwrap();
    let (code, required) = report(
        isolated(root.path())
            .env("PATH", agent_path(root.path(), "codex"))
            .args(["status", "--installation", "--agent", "codex"]),
    );
    assert_eq!(code, 1, "{required}");
    assert_eq!(
        required["summary"]["clients"][0]["missing"],
        serde_json::json!(["plugin"])
    );
    assert_eq!(required["summary"]["clients"][0]["connection"], "mcp-only");
    let next = required["summary"]["next_action"].as_str().unwrap();
    assert!(
        next.starts_with("codex: The Mash MCP tools work without the plugin"),
        "{next}"
    );
    assert!(
        next.contains(
            "When online, run `codex plugin marketplace add mashhq/mash && codex plugin add mash@mash`"
        ),
        "{next}"
    );
    assert!(!next.contains("mash init"), "{next}");
    // Without --agent, the configured agent is still expected: exit 1.
    let (code, unnamed) = report(
        isolated(root.path())
            .env("PATH", agent_path(root.path(), "codex"))
            .args(["status", "--installation"]),
    );
    assert_eq!(code, 1, "{unnamed}");
    assert_eq!(unnamed["summary"]["clients"][0]["connection"], "mcp-only");
}

#[test]
fn installation_probe_verifies_real_mash_without_index_or_models() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".codex")).unwrap();
    let executable = assert_cmd::cargo::cargo_bin!("mash").to_str().unwrap();
    let config = format!(
        "[mcp_servers.mash]\ncommand = {}\nargs = ['mcp']\n",
        toml::Value::String(executable.into())
    );
    std::fs::write(root.path().join(".codex/config.toml"), config).unwrap();
    // The plugin is not installed, so the required agent still needs attention.
    let (_, report) = report(isolated(root.path()).args([
        "status",
        "--installation",
        "--agent",
        "codex",
        "--probe",
    ]));
    let findings = report["clients"][0]["findings"].as_array().unwrap();
    assert!(
        findings
            .iter()
            .any(|finding| finding["component"] == "probe" && finding["state"] == "passed"),
        "{report}"
    );
    // A passing probe settles what the registration finding left untested.
    let mcp = findings
        .iter()
        .find(|finding| finding["component"] == "mcp")
        .unwrap();
    assert!(
        mcp["message"]
            .as_str()
            .unwrap()
            .contains("passed the MCP handshake"),
        "{mcp}"
    );
    assert!(mcp["remediation"].is_null(), "{mcp}");
    // MCP may leave an empty runtime-registry directory. The probe must never
    // create an index, model files, or a live record after its child has exited.
    let data = root.path().join("data");
    if data.exists() {
        for entry in walkdir::WalkDir::new(data) {
            let entry = entry.unwrap();
            assert!(
                entry.file_type().is_dir(),
                "unexpected probe file: {:?}",
                entry.path()
            );
            assert_ne!(entry.file_name(), "models");
        }
    }
}

#[test]
fn installation_flags_reject_ambiguous_modes() {
    for args in [
        vec!["status", "--probe"],
        vec!["status", "--agent", "codex"],
        vec!["status", "--installation", "--shared"],
        vec!["status", "--installation", "--coverage"],
    ] {
        let root = tempfile::tempdir().unwrap();
        let output = isolated(root.path()).args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(error_kind(&output), "usage");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn installation_probe_timeout_terminates_child_and_keeps_help_passive() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(".codex")).unwrap();
    std::fs::write(root.path().join(".codex/config.toml"), "[mcp_servers.mash]\ncommand = '/bin/sh'\nargs = ['-c', 'echo $$ > probe.pid; exec sleep 60']\n").unwrap();
    json(isolated(root.path()).arg("--help"));
    // The registration makes Codex expected; its missing plugin exits 1.
    let (code, _) = report(isolated(root.path()).args(["status", "--installation"]));
    assert_eq!(code, 1);
    assert!(!root.path().join("probe.pid").exists());
    let started = std::time::Instant::now();
    let (_, report) = report(isolated(root.path()).args([
        "status",
        "--installation",
        "--agent",
        "codex",
        "--probe",
    ]));
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    assert!(
        report["clients"][0]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["component"] == "probe" && finding["state"] == "failed")
    );
    let pid = std::fs::read_to_string(root.path().join("probe.pid")).unwrap();
    let process = std::path::PathBuf::from(format!("/proc/{}", pid.trim()));
    for _ in 0..50 {
        if !process.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    panic!("timed-out probe child survived CLI exit: {}", pid.trim());
}

/// `OpenCode` keeps its global config under `$XDG_CONFIG_HOME/opencode`, as
/// JSON with comments, and its registration's command is one list.
#[cfg(unix)]
#[test]
fn installation_reads_opencode_config_under_the_xdg_config_home() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join("config/opencode/opencode.jsonc");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        &config,
        "{\n  // registered by hand\n  \"mcp\": { \"mash\": { \"type\": \"local\", \"command\": [\"/bin/true\", \"mcp\"], }, },\n}\n",
    )
    .unwrap();
    // Unnamed, the registration alone makes OpenCode expected.
    let (code, value) = report(
        isolated(root.path())
            .env("PATH", agent_path(root.path(), "opencode"))
            .args(["status", "--installation"]),
    );
    assert_eq!(code, 1, "{value}");
    let summary = &value["summary"]["clients"][3];
    assert_eq!(summary["agent"], "opencode", "{value}");
    assert_eq!(summary["expected"], true, "{value}");
    assert_eq!(summary["connection"], "mcp-only", "{value}");
    assert_eq!(summary["missing"], serde_json::json!(["plugin"]), "{value}");
    let findings = value["clients"][3]["findings"].as_array().unwrap();
    let mcp = findings
        .iter()
        .find(|finding| finding["component"] == "mcp")
        .unwrap();
    assert_eq!(mcp["state"], "present", "{value}");
    assert_eq!(mcp["path"], serde_json::json!(config), "{value}");
    // The plugin is a folder `mash init` writes, not a marketplace install.
    assert_eq!(value["summary"]["next_action"], "mash init", "{value}");

    // A home-relative default is not used when XDG_CONFIG_HOME is set.
    std::fs::remove_file(&config).unwrap();
    let elsewhere = root.path().join(".config/opencode/opencode.json");
    std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    std::fs::write(
        &elsewhere,
        r#"{"mcp":{"mash":{"type":"local","command":["/bin/true"]}}}"#,
    )
    .unwrap();
    let value = json(isolated(root.path()).args(["status", "--installation"]));
    assert_eq!(value["summary"]["clients"][3]["expected"], false, "{value}");
}

/// Antigravity's `agy` CLI keeps everything under `~/.gemini/config`.
#[cfg(unix)]
#[test]
fn installation_reads_antigravity_settings_under_the_gemini_directory() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join(".gemini/config/mcp_config.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        &config,
        r#"{"mcpServers":{"mash":{"args":["mcp"],"command":"/bin/true","disabled":false}}}"#,
    )
    .unwrap();
    // Unnamed, the registration alone makes Antigravity expected.
    let (code, value) = report(
        isolated(root.path())
            .env("PATH", agent_path(root.path(), "agy"))
            .args(["status", "--installation"]),
    );
    assert_eq!(code, 1, "{value}");
    let summary = &value["summary"]["clients"][4];
    assert_eq!(summary["agent"], "antigravity", "{value}");
    assert_eq!(summary["expected"], true, "{value}");
    assert_eq!(summary["connection"], "mcp-only", "{value}");
    assert_eq!(summary["missing"], serde_json::json!(["plugin"]), "{value}");
    let findings = value["clients"][4]["findings"].as_array().unwrap();
    let mcp = findings
        .iter()
        .find(|finding| finding["component"] == "mcp")
        .unwrap();
    assert_eq!(mcp["state"], "present", "{value}");
    assert_eq!(mcp["path"], serde_json::json!(config), "{value}");
    // The plugin is a folder `mash init` writes, not a marketplace install.
    assert_eq!(value["summary"]["next_action"], "mash init", "{value}");

    // Without the `agy` CLI the repair starts with installing it.
    let (code, value) = report(
        isolated(root.path())
            .env("PATH", root.path().join("no-cli"))
            .args(["status", "--installation", "--agent", "antigravity"]),
    );
    assert_eq!(code, 1, "{value}");
    let action = value["summary"]["next_action"].as_str().unwrap();
    assert!(
        action.contains("Install the Antigravity CLI and make `agy` available on PATH"),
        "{value}"
    );
}

/// Cursor keeps its user-level servers in `~/.cursor/mcp.json`, and needs no
/// CLI for Mash to connect or repair it.
#[cfg(unix)]
#[test]
fn installation_reads_cursor_files_and_never_asks_for_its_cli() {
    let root = tempfile::tempdir().unwrap();
    let config = root.path().join(".cursor/mcp.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        &config,
        r#"{"mcpServers":{"mash":{"type":"stdio","command":"/bin/true","args":["mcp"]}}}"#,
    )
    .unwrap();
    // Unnamed and with no Cursor CLI, the entry alone makes Cursor expected.
    let (code, value) = report(
        isolated(root.path())
            .env("PATH", root.path().join("no-cli"))
            .args(["status", "--installation"]),
    );
    assert_eq!(code, 1, "{value}");
    let summary = &value["summary"]["clients"][5];
    assert_eq!(summary["agent"], "cursor", "{value}");
    assert_eq!(summary["expected"], true, "{value}");
    assert_eq!(summary["connection"], "mcp-only", "{value}");
    assert_eq!(summary["missing"], serde_json::json!(["plugin"]), "{value}");
    let findings = value["clients"][5]["findings"].as_array().unwrap();
    let mcp = findings
        .iter()
        .find(|finding| finding["component"] == "mcp")
        .unwrap();
    assert_eq!(mcp["state"], "present", "{value}");
    assert_eq!(mcp["path"], serde_json::json!(config), "{value}");
    // The repair is `mash init`, which writes the folder itself: no CLI to
    // install first.
    assert_eq!(value["summary"]["next_action"], "mash init", "{value}");
    let text = value["clients"][5].to_string();
    assert!(!text.contains("on PATH"), "{text}");
    assert!(value["scope"].as_str().unwrap().contains("Cursor"));
}

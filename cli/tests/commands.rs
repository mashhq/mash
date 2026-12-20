use super::*;

#[test]
fn connector_commands_update_status_without_a_history_service() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    let roots = directory.path();
    std::fs::write(
        &config,
        format!("version = 1\n[providers.codex]\nroots = [{roots:?}]\n"),
    )
    .unwrap();
    let run = |arguments: &[&str]| {
        let output = mash_command()
            .arg("--config")
            .arg(&config)
            .args(arguments)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(run(&["connectors", "disable", "codex"])["enabled"], false);
    let status = run(&["status"]);
    let row = status["connectors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "codex")
        .unwrap();
    assert_eq!(
        row["control"],
        serde_json::json!({"enabled": false, "generation": 1})
    );
    assert_eq!(run(&["connectors", "enable", "codex"])["enabled"], true);
    assert_eq!(run(&["connectors", "restart", "codex"])["generation"], 3);
}

#[cfg(unix)]
#[test]
fn native_owner_refuses_partial_restore_before_reading_settings() {
    let directory = tempfile::tempdir().unwrap();
    let native = directory.path().join("native");
    std::fs::create_dir(&native).unwrap();
    std::fs::write(native.join("restore.json"), b"interrupted receipt").unwrap();
    let output = mash_command()
        .arg("__service-owner")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        std::str::from_utf8(&output.stderr)
            .unwrap()
            .contains("rollback must be finalized")
    );
    assert!(!native.join("data").exists());
    assert!(!native.join("programs").exists());
    assert_eq!(
        std::fs::read(native.join("restore.json")).unwrap(),
        b"interrupted receipt"
    );
}

#[cfg(unix)]
#[test]
fn native_owner_cannot_prepare_files_while_deployment_holds_its_lock() {
    let directory = tempfile::tempdir().unwrap();
    let native = directory.path().join("native");
    std::fs::create_dir(&native).unwrap();
    let file = std::fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(native.join("owner.lock"))
        .unwrap();
    let _held = mash_model::file_lock::FileLock::try_exclusive(file)
        .unwrap()
        .unwrap();
    let output = mash_command()
        .arg("__service-owner")
        .arg(directory.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        std::str::from_utf8(&output.stderr)
            .unwrap()
            .contains("already running")
    );
    assert_eq!(std::fs::read_dir(&native).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn deployment_gate_is_checked_before_server_configuration_or_storage() {
    let directory = tempfile::tempdir().unwrap();
    let output = Command::cargo_bin("mash-server")
        .unwrap()
        .arg("--server-config")
        .arg(directory.path().join("missing.toml"))
        .arg("--deployment-gate")
        .arg(directory.path().join("missing-gate.json"))
        .env_remove("MASH_TRACE")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        error["error"]["message"],
        "could not read deployment admission receipt"
    );
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn pending_deployment_refuses_paid_search_replay_before_opening_storage() {
    let directory = tempfile::tempdir().unwrap();
    let gate = directory.path().join("gate.json");
    let receipt = serde_json::json!({
        "revision": env!("MASH_BUILD_REVISION"),
        "operation": "b".repeat(32),
        "probe_token": "c".repeat(64),
        "phase": "pending"
    });
    std::fs::write(&gate, serde_json::to_vec(&receipt).unwrap()).unwrap();
    let output = Command::cargo_bin("mash-server")
        .unwrap()
        .arg("--server-config")
        .arg(directory.path().join("missing.toml"))
        .arg("--deployment-gate")
        .arg(&gate)
        .arg("--replay-views")
        .env_remove("MASH_TRACE")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(
        error["error"]["message"],
        "search replay requires an activated deployment"
    );
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn native_deployment_preflight_dispatches_without_extending_public_commands() {
    let help = mash_command().arg("--help").output().unwrap();
    assert!(help.status.success());
    let help = String::from_utf8(help.stdout).unwrap();
    for (argument, message) in [
        (
            "__service-check-readiness",
            "internal readiness check requires DIRECTORY",
        ),
        (
            "__service-backup-deployment",
            "internal deployment backup requires DIRECTORY NEW_JOB PREVIOUS_MASH PREVIOUS_REVISION CANDIDATE_REVISION OPERATION",
        ),
        (
            "__service-restore-deployment",
            "internal deployment restore requires DIRECTORY JOB PREVIOUS_REVISION CANDIDATE_REVISION OPERATION",
        ),
        (
            "__service-finalize-rollback",
            "internal rollback finalization requires DIRECTORY JOB PREVIOUS_REVISION CANDIDATE_REVISION OPERATION",
        ),
        (
            "__service-inspect-deployment",
            "internal deployment operation requires DIRECTORY REVISION OPERATION",
        ),
        (
            "__service-probe-deployment",
            "internal deployment operation requires DIRECTORY REVISION OPERATION",
        ),
        (
            "__service-activate-deployment",
            "internal deployment operation requires DIRECTORY REVISION OPERATION",
        ),
        (
            "__service-stage-deployment",
            "internal deployment stage requires DIRECTORY REVISION OPERATION",
        ),
        (
            "__service-preflight",
            "internal service preflight requires DIRECTORY CANDIDATE_SERVER",
        ),
        (
            "__service-checkpoint",
            "internal service checkpoint requires DIRECTORY",
        ),
        (
            "__service-rehearse",
            "internal service rehearsal requires DIRECTORY CANDIDATE_SERVER NEW_JOB_DIRECTORY",
        ),
    ] {
        let output = mash_command().arg(argument).output().unwrap();
        assert!(!output.status.success());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["message"], message);
        assert!(!help.contains(argument));
    }
}

#[test]
fn standalone_server_has_separate_arguments_and_side_effect_free_information() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("missing.toml");
    for flag in ["--help", "-h", "--version", "-V", "--version-info"] {
        let output = Command::cargo_bin("mash-server")
            .unwrap()
            .args(["--server-config", missing.to_str().unwrap(), flag])
            .env_remove("MASH_TRACE")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(output.stderr, [] as [u8; 0]);
        if flag == "--help" || flag == "-h" {
            // Help is plain text for a person; everything else is JSON.
            let help = std::str::from_utf8(&output.stdout).unwrap();
            assert!(help.contains("mash-server"));
            assert!(help.contains("--server-config"));
            assert!(!help.contains("--db"));
            assert!(!help.contains("--config "));
            assert!(!help.contains("--setup"));
            assert!(!help.contains("--remove"));
            assert!(!help.contains("--port"));
            assert!(!help.contains("--deployment-gate"));
            assert!(help.contains("--version-info"));
        } else if flag != "--version-info" {
            assert_eq!(
                std::str::from_utf8(&output.stdout).unwrap(),
                concat!("mash-server ", env!("CARGO_PKG_VERSION"), "\n")
            );
        } else {
            let response: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(response["version"], env!("CARGO_PKG_VERSION"));
            assert!(response["postgres_schema"].as_i64().unwrap() > 0);
            assert_eq!(
                response["postgres_schema"],
                run_json(&["--version-info"])["postgres_schema"]
            );
            assert_eq!(response.as_object().unwrap().len(), 2);
        }
    }
    for args in [
        vec![],
        vec!["serve"],
        vec!["mcp"],
        vec!["dash"],
        vec!["--db", "somewhere"],
        vec!["--setup", "--add-node", "personal/laptop"],
        vec!["--remove"],
        vec!["--port", "8787"],
    ] {
        let output = Command::cargo_bin("mash-server")
            .unwrap()
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(super::error_kind(&output), "usage");
    }
    let output = mash_command().args(["serve", "--help"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(super::error_kind(&output), "usage");
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn retired_worker_entry_points_are_usage_errors() {
    for args in [
        vec!["search", "needle", "--no-worker"],
        vec!["mcp", "--worker"],
        vec!["--internal-search-worker", "socket"],
    ] {
        let output = mash_command().args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stdout, [] as [u8; 0]);
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "usage");
    }
}

#[test]
fn service_owns_view_rebuilds_and_retired_local_flags_are_rejected() {
    for (current, retired) in [
        ("--replay-views", "--replay-gold"),
        ("--activate-views", "--activate-gold"),
    ] {
        let output = Command::cargo_bin("mash-server")
            .unwrap()
            .arg("--help")
            .output()
            .unwrap();
        assert!(output.status.success());
        let help = std::str::from_utf8(&output.stdout).unwrap();
        assert!(help.contains(current), "{help}");
        assert!(!help.contains(retired), "{help}");
        let output = Command::cargo_bin("mash-server")
            .unwrap()
            .arg(retired)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "usage");
    }
    let output = mash_command().args(["index", "--help"]).output().unwrap();
    assert!(output.status.success());
    let help = std::str::from_utf8(&output.stdout).unwrap();
    for retired in ["--rebuild-local-views", "--rebuild-local-gold"] {
        assert!(!help.contains(retired), "{help}");
        let output = mash_command().args(["index", retired]).output().unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(super::error_kind(&output), "usage");
    }
}

#[test]
fn opt_in_tracing_preserves_cli_json_and_excludes_configured_paths() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("private-configuration-canary.toml");
    std::fs::write(&config, "version = 1\nproviders = {}\n").unwrap();
    for enabled in [false, true] {
        let mut command = mash_command();
        command.args(["--config", config.to_str().unwrap(), "status"]);
        if enabled {
            command.env("MASH_TRACE", "1");
        } else {
            command.env_remove("MASH_TRACE");
        }
        let output = command.output().unwrap();
        assert!(output.status.success());
        let status: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(status["ready"], false);
        let diagnostics = String::from_utf8(output.stderr).unwrap();
        assert!(!diagnostics.contains("private-configuration-canary"));
        if enabled {
            assert!(diagnostics.contains("request_id"));
            for line in diagnostics.lines() {
                let _: Value = serde_json::from_str(line).unwrap();
            }
        } else {
            assert_eq!(diagnostics, "");
        }
    }
}

#[test]
fn bare_invocation_prints_help_without_starting_an_interface() {
    mash_command()
        .assert()
        .failure()
        .stderr(predicate::str::contains("Usage:"));
}

#[test]
fn dashboard_startup_explains_an_occupied_local_address() {
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = occupied.local_addr().unwrap().to_string();
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.toml");
    std::fs::write(&config, "version = 1\nproviders = {}\n").unwrap();
    let output = mash_command()
        .arg("--config")
        .arg(&config)
        .args(["dash", "--listen", &address])
        .env_remove("MASH_TRACE")
        .timeout(HANG_GUARD)
        .output()
        .unwrap();

    assert!(!output.status.success());
    assert_eq!(output.stdout, [] as [u8; 0]);
    let body: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(body["error"]["kind"], "configuration");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains(&format!("{address} is already in use")));
    assert!(message.contains("--listen \"127.0.0.1:0\""));
}

#[test]
fn informational_flags_succeed_without_initializing_application_resources() {
    let directory = tempfile::tempdir().unwrap();
    let missing = directory.path().join("unavailable");
    for arguments in [
        vec!["--help"],
        vec!["-h"],
        vec!["search", "--help"],
        vec!["index", "--help"],
        vec!["mcp", "--help"],
        vec!["models", "install", "--help"],
        vec!["--version"],
        vec!["-V"],
        vec!["--version-info"],
        vec!["search", "--version-info"],
    ] {
        let output = mash_command()
            .args(["--config", missing.to_str().unwrap()])
            .args(["--models-dir", missing.to_str().unwrap()])
            .args(&arguments)
            .env_remove("MASH_TRACE")
            .env("HOME", directory.path())
            .env("XDG_CONFIG_HOME", directory.path())
            .env("XDG_DATA_HOME", directory.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{arguments:?}: {output:?}");
        assert!(output.stderr.is_empty(), "{arguments:?}");
        if arguments.contains(&"--version") || arguments.contains(&"-V") {
            assert_eq!(
                std::str::from_utf8(&output.stdout).unwrap(),
                concat!("mash ", env!("CARGO_PKG_VERSION"), "\n"),
                "{arguments:?}"
            );
        } else if arguments.contains(&"--version-info") {
            let response: Value = serde_json::from_slice(&output.stdout).unwrap();
            assert_eq!(response["version"], env!("CARGO_PKG_VERSION"));
            assert!(response["postgres_schema"].as_i64().is_some_and(|v| v > 0));
            assert_eq!(
                response["record_citations"],
                serde_json::json!(["message_id", "session_id"])
            );
            assert_eq!(
                response["session_citations"],
                serde_json::json!(["claude-code", "codex", "copilot"])
            );
            // The commit the binary was built from, which tells two copies
            // of one version apart.
            let build = response["build"].as_str().unwrap();
            assert!(build.len() == 40 && build.bytes().all(|b| b.is_ascii_hexdigit()));
            assert_eq!(response.as_object().unwrap().len(), 5);
        } else {
            // Plain text a person can read, not a JSON string with escapes.
            let help = std::str::from_utf8(&output.stdout).unwrap();
            assert!(
                serde_json::from_str::<Value>(help).is_err(),
                "{arguments:?}"
            );
            assert!(help.lines().count() > 3, "{arguments:?}");
            assert!(help.contains("Usage:"), "{arguments:?}");
            assert!(help.contains("--help"), "{arguments:?}");
            if arguments == ["--help"] || arguments == ["-h"] {
                let dashboard_available = mash_dash::has_web_dashboard();
                assert_eq!(
                    help.contains("browser dashboard with mash dash"),
                    dashboard_available
                );
                if !dashboard_available {
                    assert!(help.contains("from the terminal with mash search"));
                }
                assert!(help.contains("connect an agent with mash init"));
            }
        }
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
    }
}

#[test]
fn missing_and_invalid_cli_arguments_remain_json_usage_errors() {
    for arguments in [
        vec![],
        vec!["--unknown"],
        vec!["search"],
        vec!["serve"],
        vec!["index", "--connector-batch", "batch.json"],
        vec!["index", "--shared"],
    ] {
        let output = mash_command()
            .args(&arguments)
            .env_remove("MASH_TRACE")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
        assert!(output.stdout.is_empty(), "{arguments:?}");
        let error: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "usage", "{arguments:?}");
        assert_eq!(error["error"]["retryable"], false);
    }
}

#[test]
fn removed_commands_are_rejected() {
    for command in ["list", "sources"] {
        mash_command().arg(command).assert().failure();
    }
    for option in ["--stage-views", "--discard-staged-views"] {
        let output = Command::cargo_bin("mash-server")
            .expect("mash-server binary")
            .args(["--server-config", "nonexistent-server.toml", option])
            .output()
            .expect("mash-server");
        assert!(!output.status.success());
        assert_eq!(super::error_kind(&output), "usage");
    }
}

#[test]
fn cargo_and_ci_make_semantic_support_unconditional() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // The search crate's manifest holds the model dependencies.
    let manifest = std::fs::read_to_string(root.join("crates/mash-search/Cargo.toml"))
        .expect("search crate manifest");
    let top = std::fs::read_to_string(root.join("Cargo.toml")).expect("Cargo manifest");
    let ci = std::fs::read_to_string(root.join(".github/workflows/ci.yml")).expect("CI workflow");
    // The release's build steps, shared with every main commit's artifacts.
    let release = std::fs::read_to_string(root.join(".github/workflows/build-binaries.yml"))
        .expect("release build workflow");

    let configuration: toml::Table = toml::from_str(&manifest).unwrap();
    let dependencies = configuration["dependencies"].as_table().unwrap();
    let fastembed = &dependencies["fastembed"];
    assert_eq!(
        fastembed
            .get("default-features")
            .and_then(toml::Value::as_bool),
        Some(false)
    );
    assert_ne!(
        fastembed.get("optional").and_then(toml::Value::as_bool),
        Some(true)
    );
    assert_eq!(
        dependencies["console-subscriber"]
            .get("optional")
            .and_then(toml::Value::as_bool),
        Some(true)
    );
    assert!(!manifest.contains("semantic = [") && !top.contains("semantic = ["));
    assert!(ci.contains("cargo nextest run --profile ci"));
    assert!(!ci.contains("--no-default-features"));
    assert!(release.contains("cargo build --release --locked"));
    assert!(!release.contains("--no-default-features"));
    assert!(!root.join("app/semantic_disabled.rs").exists());
}

#[test]
fn maintained_repository_is_independent_and_minimal() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for removed in ["src", "tests", "benches", "fuzz", "scripts"] {
        assert!(!root.join(removed).exists(), "stale surface: {removed}");
    }
    for manifest in [
        "Cargo.toml",
        "app/Cargo.toml",
        "crates/mash-search/Cargo.toml",
        "crates/mash-storage/Cargo.toml",
        "crates/mash-protocol/Cargo.toml",
        "crates/mash-history/Cargo.toml",
    ] {
        let manifest = std::fs::read_to_string(root.join(manifest)).expect("Cargo manifest");
        for removed in ["franken", "asupersync", "toon", "msgpack"] {
            assert!(!manifest.to_ascii_lowercase().contains(removed));
        }
    }
}

/// B-012: the model download's size, source and destination are visible
/// before anything is downloaded.
#[test]
fn models_install_help_states_download_size_source_and_directory() {
    let help = |arguments: &[&str]| {
        let output = mash_command()
            .args(arguments)
            .arg("--help")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let install = help(&["models", "install"]);
    for part in [
        "about 177 MB",
        "https://huggingface.co",
        "HF_ENDPOINT",
        "~/.mash/models",
        "--models-dir",
    ] {
        assert!(install.contains(part), "{install}");
    }
    let init = help(&["init"]);
    assert!(init.contains("[default: ~/.mash/models]"), "{init}");
}

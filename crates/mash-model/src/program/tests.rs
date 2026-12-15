use super::{Program, exit_status, of};
use crate::tools::ToolCall;
use serde_json::{Value, json};

fn call(name: &str, input: Value) -> ToolCall {
    ToolCall {
        execution: None,
        name: Some(name.into()),
        call_id: Some("c1".into()),
        input: Some(input),
    }
}

fn program(command: &str) -> Option<String> {
    match of(&call("Bash", json!({ "command": command }))) {
        Some(Program::Named(name)) => Some(name),
        Some(Program::Unclassified) => None,
        None => panic!("a shell call"),
    }
}

#[test]
fn wrappers_that_only_prepare_a_run_are_taken_away() {
    for (command, expected) in [
        ("cargo test -p mash", "cargo"),
        ("cd /work/app && cargo build", "cargo"),
        ("cd /work/app; cd sub && git status", "git"),
        ("RUST_LOG=debug FOO=1 cargo run", "cargo"),
        ("env -i PATH=/bin npm test", "npm"),
        ("export PATH=/x:$PATH && pnpm run lint", "pnpm"),
        ("source .venv/bin/activate && pytest -q", "pytest"),
        ("set -euo pipefail; uv run pytest", "uv"),
        ("timeout 300 cargo test", "cargo"),
        ("sudo -n /usr/bin/apt-get install -y jq", "apt-get"),
        ("nice -n 10 make -j4", "make"),
        ("nohup ./serve.sh > log 2>&1 &", "serve.sh"),
        (
            "/home/james/.local/bin/agent-test cargo clippy --all-targets",
            "cargo",
        ),
        ("bash -lc 'cd /w && just iterate'", "just"),
        ("/bin/zsh -c \"timeout 5 rg needle\"", "rg"),
        ("python3 - <<'EOF'\nprint(1)\nEOF", "python3"),
        ("git log --oneline | head -5", "git"),
        ("(cd web && pnpm build)", "pnpm"),
        ("bash script.sh", "bash"),
    ] {
        assert_eq!(program(command).as_deref(), Some(expected), "{command}");
    }
}

#[test]
fn what_cannot_be_read_literally_is_unclassified_never_guessed() {
    for command in [
        "for f in *.rs; do wc -l \"$f\"; done",
        "if true; then make; fi",
        "{ cargo test; }",
        "$EDITOR notes.md",
        "\"$(which cargo)\" test",
        "cd /work",
        "",
        "bash -c \"$SCRIPT\"",
        "1password-cli read",
    ] {
        assert_eq!(program(command), None, "{command:?}");
    }
}

#[test]
fn codex_argument_vectors_and_encoded_arguments_are_read() {
    let vector = call(
        "shell",
        json!({"command": ["bash", "-lc", "cd /w && cargo fmt --check"], "workdir": "/w"}),
    );
    assert_eq!(of(&vector), Some(Program::Named("cargo".into())));
    let encoded = call(
        "functions.exec_command",
        Value::String(json!({"cmd": "git push"}).to_string()),
    );
    assert_eq!(of(&encoded), Some(Program::Named("git".into())));
    // Not a shell tool, or no command: no program at all.
    assert_eq!(of(&call("Read", json!({"file_path": "/x"}))), None);
    assert_eq!(of(&call("Bash", json!({"description": "x"}))), None);
}

#[test]
fn exit_status_is_read_from_recorded_items_and_function_outputs_only() {
    assert_eq!(
        exit_status(r#"{"type":"commandExecution","command":"ls","exitCode":2}"#),
        Some(2)
    );
    assert_eq!(
        exit_status(r#"{"output":"ok","metadata":{"exit_code":0,"duration_seconds":1.2}}"#),
        Some(0)
    );
    assert_eq!(exit_status("Exit code 1\nerror"), None);
    assert_eq!(exit_status(r#"{"output":"no status"}"#), None);
    assert_eq!(exit_status(r#"{"exitCode":99999999999}"#), None);
}

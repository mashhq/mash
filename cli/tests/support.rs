use super::{Command, Path, Value};

pub(super) use crate::test_support::{HANG_GUARD, create_valid_model_marker};

/// The built `mash`. Tests start it through [`mash_command`] or
/// [`mash_process`]; this is for a test that needs only its path, or starts
/// it under another name and turns the usage log off itself.
pub(super) fn mash_executable() -> &'static Path {
    assert_cmd::cargo::cargo_bin!("mash")
}

/// The built `mash` as every test here starts it: with its usage log off.
/// What a test starts is the real program, which records each command in the
/// usage log beside its configuration, and a command that names none would
/// record in the developer's own `~/.mash/usage.sqlite3`. A test of the log
/// itself removes `MASH_USAGE` and gives the program a home of its own.
/// `MASH_BIN` is removed so that `mash mcp` runs this build as its back end,
/// not a copy the developer's environment names.
pub(super) fn mash_command() -> Command {
    let mut command = Command::new(mash_executable());
    command.env("MASH_USAGE", "0").env_remove("MASH_BIN");
    command
}

/// [`mash_command`] as the standard library's command, for a test that keeps
/// the child process.
pub(super) fn mash_process() -> std::process::Command {
    let mut command = std::process::Command::new(mash_executable());
    command.env("MASH_USAGE", "0").env_remove("MASH_BIN");
    command
}

/// No test names the built `mash` but the three functions above, so that
/// none starts it with the usage log on by oversight.
#[test]
fn every_test_starts_mash_with_its_usage_log_off() {
    fn sources(directory: &Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("cli/tests");
    let mut found = Vec::new();
    sources(&tests, &mut found);
    assert!(found.len() > 10, "the CLI contract tests are in {tests:?}");
    let own = tests.join("support.rs");
    let named: Vec<_> = found
        .into_iter()
        .filter(|path| *path != own)
        .filter(|path| {
            let source = std::fs::read_to_string(path).unwrap();
            [
                "cargo_bin(\"mash\")",
                "cargo_bin!(\"mash\")",
                "CARGO_BIN_EXE_mash\"",
            ]
            .iter()
            .any(|name| source.contains(name))
        })
        .collect();
    assert_eq!(
        named,
        Vec::<std::path::PathBuf>::new(),
        "start mash with mash_command() or mash_process()"
    );
}

pub(super) fn run_json(arguments: &[&str]) -> Value {
    let output = mash_command().args(arguments).output().expect("run mash");
    assert!(
        output.status.success(),
        "mash failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("JSON response")
}

pub(super) fn error_kind(output: &std::process::Output) -> Value {
    serde_json::from_slice::<Value>(&output.stderr).unwrap_or_else(|error| {
        panic!(
            "typed error: {error}; status={:?}; stdout={}; stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })["error"]["kind"]
        .clone()
}

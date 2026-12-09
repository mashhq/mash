//! Building the Insights runtime's Python environment with Mash's own `uv`:
//! a Python that `uv` installs under the service's directory and the locked
//! packages, exactly as the container image is built. Nothing of this
//! user's own `uv`, Python or their settings is read or changed.
use super::super::children::PYTHON_VARIABLES;
use super::super::database::{append, without_variables};
use crate::AppError;
use std::ffi::OsString;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

/// The Python the runtime runs on, as the container image's.
pub(super) const PYTHON: &str = "3.12";
/// Python and about 0.4 GB of packages over a slow connection.
const BUILD: Duration = Duration::from_mins(30);
const CHECK: Duration = Duration::from_mins(2);
/// The most of what `uv` said that an error repeats.
const SAID: usize = 700;

/// What one build reads and writes.
pub(super) struct Build<'a> {
    /// The pinned `uv`.
    pub(super) uv: &'a Path,
    /// The package as written out from this `mash`.
    pub(super) source: &'a Path,
    /// The environment to create.
    pub(super) environment: &'a Path,
    /// Where `uv` installs the Python it downloads.
    pub(super) python: &'a Path,
    pub(super) log: &'a Path,
}

/// `uv`'s arguments: the locked packages only, the package itself installed
/// as a copy, as `deployment/compose/insights.Dockerfile` does.
pub(super) const ARGUMENTS: [&str; 6] = [
    "sync",
    "--frozen",
    "--no-dev",
    "--no-editable",
    "--python",
    PYTHON,
];

impl Build<'_> {
    /// Every `uv` setting that matters, stated: none is left to this user's
    /// environment or configuration files, which the build does not read.
    pub(super) fn variables(&self) -> Vec<(&'static str, OsString)> {
        let text = |value: &str| OsString::from(value);
        vec![
            ("UV_PROJECT_ENVIRONMENT", self.environment.into()),
            ("UV_PYTHON_INSTALL_DIR", self.python.into()),
            // Only a Python `uv` installed there: never the system's.
            ("UV_PYTHON_PREFERENCE", text("only-managed")),
            ("UV_PYTHON_DOWNLOADS", text("automatic")),
            // No link to that Python is put on this user's PATH.
            ("UV_PYTHON_INSTALL_BIN", text("0")),
            // Downloads are unpacked into the environment and not kept.
            ("UV_NO_CACHE", text("1")),
            ("UV_NO_CONFIG", text("1")),
            ("UV_LINK_MODE", text("copy")),
            ("UV_COMPILE_BYTECODE", text("1")),
            ("UV_NO_PROGRESS", text("1")),
        ]
    }

    /// Create the environment. A failure removes what was built and says
    /// what `uv` said.
    pub(super) async fn run(&self) -> Result<(), AppError> {
        let mut command = tokio::process::Command::new(self.uv);
        without_variables(&mut command, PYTHON_VARIABLES);
        let log = append(self.log)?;
        let status = command
            .args(ARGUMENTS)
            .envs(self.variables())
            .current_dir(self.source)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(AppError::io)?)
            .stderr(log)
            .kill_on_drop(true)
            .status();
        let failed = match tokio::time::timeout(BUILD, status).await {
            Ok(Ok(status)) if status.success() => return Ok(()),
            Ok(Ok(_)) => "`uv` could not build its environment".to_owned(),
            Ok(Err(error)) => format!("`uv` could not be run ({error})"),
            Err(_) => format!(
                "`uv` did not finish within {} minutes",
                BUILD.as_secs() / 60
            ),
        };
        let _ = std::fs::remove_dir_all(self.environment);
        let said = std::fs::read_to_string(self.log).unwrap_or_default();
        let said: String = said
            .trim()
            .chars()
            .rev()
            .take(SAID)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        Err(AppError::shared(format!(
            "The Mash Insights runtime was not installed: {failed}. It said: {said}\nAll of it is in {}. Nothing else was changed; check that this computer reaches pypi.org and github.com, then run `mash insights install` again.",
            self.log.display()
        )))
    }
}

/// The runtime's executable in an environment.
pub(super) fn executable(environment: &Path) -> std::path::PathBuf {
    environment.join("bin").join("mash-insights")
}

/// Whether the environment's runtime starts: its `--help` imports the
/// package and what it needs at once.
pub(super) async fn runs(environment: &Path) -> bool {
    let mut command = tokio::process::Command::new(executable(environment));
    without_variables(&mut command, PYTHON_VARIABLES);
    let status = command
        .arg("--help")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .status();
    matches!(
        tokio::time::timeout(CHECK, status).await,
        Ok(Ok(status)) if status.success()
    )
}

/// The numerical libraries ship their own test suites inside the installed
/// packages. Nothing here runs them; the container image removes them too.
pub(super) fn remove_package_tests(directory: &Path) {
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if matches!(entry.file_name().to_str(), Some("tests" | "test")) {
            let _ = std::fs::remove_dir_all(path);
        } else {
            remove_package_tests(&path);
        }
    }
}

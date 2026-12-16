//! `mash insights install` and `mash insights uninstall` for a service
//! without containers: the Mash Insights runtime, which draws charts and
//! runs the numerical analyses, as a fourth program under the owner. The
//! install is this explicit command only. It downloads Mash's own pinned
//! `uv`, writes out the package built into this `mash`, and has `uv` build a
//! Python environment for it under the service's directory.
use super::install::PYTHON;
use super::layout::Layout;
use super::release::Program;
use super::state::{Child, State};
use crate::AppError;
use crate::core::stack::files::{INSIGHTS_PORT, SETTINGS, VERSION_FILE, setting};
use crate::core::stack::insights::{Outcome, Response};
use crate::core::stack::progress::Display;
use crate::core::stack::{Host, Platform};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod build;
pub(super) mod environment;
mod readiness;
mod removal;
pub(super) mod source;
#[cfg(test)]
mod tests;

pub(super) use build::{outdated, rebuild};
pub(super) use removal::remove_files;
pub(in crate::core::stack) use removal::uninstall;

const STEPS: u8 = 5;
/// The record of what is installed, written last and removed first.
const MANIFEST: &str = "installed.json";
const LOG: &str = "insights-install";
/// How long the runtime has to answer its health check once started.
const HEALTHY: Duration = Duration::from_mins(2);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Manifest {
    /// The Mash release whose package the environment holds.
    version: String,
    /// The digest of that package's files, which changes between builds of
    /// one release; a record from before it was kept reads as empty.
    #[serde(default)]
    package: String,
    uv: String,
    python: String,
    /// The environment's directory under `insights`.
    environment: String,
}

/// The runtime as installed.
pub(super) struct Installed {
    pub(super) program: PathBuf,
    /// The Mash release it was installed by.
    version: String,
    /// The digest of the package it was built from.
    package: String,
}

fn manifest(layout: &Layout) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(layout.insights().join(MANIFEST)).ok()?).ok()
}

/// The installed runtime, when the record names one that is there.
pub(super) fn installed(layout: &Layout) -> Option<Installed> {
    let manifest = manifest(layout)?;
    let program = environment::executable(&layout.insights().join(&manifest.environment));
    program.is_file().then_some(Installed {
        program,
        version: manifest.version,
        package: manifest.package,
    })
}

/// Bytes under `path`, without following links.
fn size(path: &Path) -> u64 {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !metadata.is_dir() {
        return metadata.len();
    }
    std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| size(&entry.path()))
        .sum()
}

fn megabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

/// Why the runtime cannot be installed on this system, where it cannot.
const fn refusal(platform: Platform) -> Option<&'static str> {
    match platform {
        Platform::LinuxX86_64 | Platform::LinuxAarch64 | Platform::MacosAarch64 => None,
        Platform::MacosX86_64 => platform.unsupported(),
        Platform::Windows | Platform::Other => Some(
            "The Mash Insights runtime is not installed by itself on this system: it is part of the Mash service in containers, which `mash services start` runs. Nothing was changed.",
        ),
    }
}

/// The directories of environments and package sources other than `keep`.
fn others(layout: &Layout, keep: &[&str]) -> Vec<PathBuf> {
    std::fs::read_dir(layout.insights())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            (name.starts_with("env-") || name.starts_with("source-"))
                && !keep.contains(&name.as_ref())
        })
        .map(|entry| entry.path())
        .collect()
}

/// Wait until the runtime the owner started answers its health check.
async fn healthy(layout: &Layout, port: &str) -> Result<(), AppError> {
    let began = Instant::now();
    let client = reqwest::Client::new();
    loop {
        let asked = client
            .get(format!("http://127.0.0.1:{port}/healthz"))
            .timeout(Duration::from_secs(3))
            .send();
        if asked.await.is_ok_and(|answer| answer.status().is_success()) {
            return Ok(());
        }
        let gave_up = State::read(layout)
            .and_then(|state| state.failure())
            .filter(|(child, _)| *child == Child::Insights);
        if let Some((child, error)) = gave_up {
            return Err(AppError::shared(format!(
                "The Mash Insights runtime was installed and does not stay running. {} {error}.",
                child.title()
            )));
        }
        if began.elapsed() > HEALTHY {
            return Err(AppError::shared(format!(
                "The Mash Insights runtime was installed and did not answer within {} minutes. What it said is in {}.",
                HEALTHY.as_secs() / 60,
                layout.log(Child::Insights.name()).display()
            )));
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// The settings of a service this release started, or why the runtime
/// cannot be installed into it yet.
fn settings(host: &Host, again: &str) -> Result<String, AppError> {
    let version = env!("CARGO_PKG_VERSION");
    let started = std::fs::read_to_string(host.directory.join(VERSION_FILE)).unwrap_or_default();
    if started.trim() != version {
        return Err(AppError::configuration(format!(
            "The Mash service on this computer was last started by Mash {}, and this is Mash {version}. Run `mash services start` to bring it to this release, then `{again}` again. Nothing was changed.",
            started.trim()
        )));
    }
    std::fs::read_to_string(host.directory.join(SETTINGS)).map_err(AppError::io)
}

/// Whether a running service must restart to run the runtime installed
/// now: it was added, removed or rebuilt. A runtime that keeps running after
/// a rebuild still holds the old package.
const fn restart_needed(wanted: bool, runs: bool, rebuilt: bool) -> bool {
    wanted != runs || (wanted && rebuilt)
}

/// Restart a running service so its owner runs what is installed now.
/// `rebuilt` says the runtime's environment was built again. Returns
/// whether it did.
async fn apply(host: &Host, layout: &Layout, again: &str, rebuilt: bool) -> Result<bool, AppError> {
    if !super::launch::running(layout) {
        return Ok(false);
    }
    let wanted = installed(layout).is_some();
    let state = State::read(layout);
    let runs = state
        .as_ref()
        .is_some_and(|state| state.child(Child::Insights).is_some());
    let failed = state.is_none_or(|state| state.failure().is_some());
    if !failed && !restart_needed(wanted, runs, rebuilt) {
        return Ok(false);
    }
    // The settings of a service set up before the runtime could be
    // installed get the runtime's port and token here.
    let prepared = crate::core::stack::files::prepare(
        host,
        env!("CARGO_PKG_VERSION"),
        Some(crate::core::stack::Runtime::Native),
    )
    .await?;
    super::restart(host, layout, &prepared.settings, again).await?;
    if wanted {
        let port = setting(&prepared.settings, INSIGHTS_PORT)
            .ok_or_else(|| AppError::internal("the service settings hold no Insights port"))?;
        healthy(layout, port).await?;
    }
    Ok(true)
}

/// Install the runtime, or repair or upgrade the one that is there, and
/// have a running service use it.
#[expect(
    clippy::too_many_lines,
    reason = "the install's numbered steps, in the order a person sees them"
)]
pub(in crate::core::stack) async fn install(host: &Host) -> Result<Response, AppError> {
    use std::io::IsTerminal as _;
    const AGAIN: &str = "mash insights install";
    let began = Instant::now();
    let version = env!("CARGO_PKG_VERSION");
    if let Some(reason) = refusal(host.platform) {
        return Err(AppError::configuration(reason));
    }
    settings(host, AGAIN)?;
    eprintln!(
        "Installing the Mash Insights runtime {version} for the Mash service on this computer. A first install downloads Python and the analysis libraries, {}; they take {} on disk.",
        crate::core::stack::sizes::INSIGHTS_DOWNLOAD,
        crate::core::stack::sizes::INSIGHTS_DISK
    );
    let mut display =
        Display::with_steps(std::io::stderr(), std::io::stderr().is_terminal(), STEPS);
    let layout = Layout::new(&host.directory);
    layout.create().map_err(AppError::io)?;
    let lock = super::start_lock(&layout)?;
    display.did(
        1,
        "The service here runs without containers",
        began.elapsed(),
    );

    let programs = layout.programs();
    let uv = build::uv(host)?;
    super::install::remove_staging(&programs);
    if uv.installed(&programs) {
        display.did(
            2,
            &format!("{} already downloaded", Program::Uv.title()),
            began.elapsed(),
        );
    } else {
        let total = megabytes(uv.asset.size);
        display.note(&format!(
            "[2/{STEPS}] Downloading {}, {total} MB",
            Program::Uv.title()
        ));
        let mut received = |bytes: u64| {
            display.doing(
                2,
                &format!(
                    "Downloading {}: {} of {total} MB",
                    Program::Uv.title(),
                    megabytes(bytes)
                ),
            );
        };
        uv.install(&programs, &mut received).await?;
        display.did(
            2,
            &format!("Downloaded {}, {total} MB", Program::Uv.title()),
            began.elapsed(),
        );
    }

    let target = build::Target::new(&layout);
    let environment = target.environment.clone();
    let outcome = match manifest(&layout) {
        None => Outcome::Installed,
        Some(previous) if previous.version != version => Outcome::Upgraded,
        Some(previous)
            if previous == target.manifest && readiness::check(&environment).await.is_ok() =>
        {
            Outcome::Current
        }
        Some(_) => Outcome::Repaired,
    };
    if outcome == Outcome::Current {
        display.did(3, "The runtime's environment is in place", began.elapsed());
    } else {
        let doing = format!(
            "Installing Python {} and the analysis libraries; this takes a few minutes",
            environment::PYTHON
        );
        display.note(&format!("[3/{STEPS}] {doing}"));
        display.doing(3, &doing);
        build::environment(&layout, &uv, &target).await?;
        display.did(
            3,
            &format!(
                "Installed Python {} and the analysis libraries, {} MB",
                environment::PYTHON,
                megabytes(size(&environment) + size(&programs.join(PYTHON)))
            ),
            began.elapsed(),
        );
    }
    display.doing(4, "Checking that the runtime runs");
    if outcome != Outcome::Current {
        build::record(&layout, &target).await?;
    }
    display.did(4, "The runtime runs", began.elapsed());

    display.doing(5, "Restarting the service with the runtime");
    let restarted = apply(host, &layout, AGAIN, outcome != Outcome::Current).await?;
    display.did(
        5,
        if restarted {
            "Restarted the service; it now runs the runtime"
        } else if super::launch::running(&layout) {
            "The service already runs the runtime"
        } else {
            "The service is stopped; `mash services start` starts it with the runtime"
        },
        began.elapsed(),
    );
    build::remove_earlier(&layout, &target);
    drop(lock);
    Ok(Response {
        outcome,
        version: version.to_owned(),
        environment_bytes: size(&environment),
        python_bytes: size(&programs.join(PYTHON)),
        uv_bytes: size(&uv.directory(&programs)),
        directory: Some(environment),
        restarted,
        elapsed_ms: crate::progress::milliseconds(began),
    })
}

/// What `mash doctor` says about the runtime here: `None` when one is
/// installed. A start that could not rebuild an earlier release's runtime
/// left the service without one, which is a warning in place of the note.
/// Returns what to say and whether it is that warning.
pub(super) fn note(layout: &Layout) -> Option<(&'static str, bool)> {
    let failed = layout.insights().join(build::FAILED).exists();
    let said = if installed(layout).is_some() {
        return None;
    } else if failed {
        Some(
            "The Mash Insights runtime could not be rebuilt for this Mash release when the service was started, so the service runs without it. Themes, clusters, the project timeline and chart export need it.",
        )
    } else {
        Some(
            "The Mash Insights runtime is not installed. Themes, clusters, the project timeline and chart export need it; everything else works without it.",
        )
    };
    said.map(|said| (said, failed))
}

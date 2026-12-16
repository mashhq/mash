//! The Insights runtime of a service in containers: a container in the
//! Compose profile `insights`, which is off until `mash insights install`
//! turns it on in the service's settings and off again with
//! `mash insights uninstall`. A later `mash services start` follows the
//! settings. Its saved reports are in their own volume, which stays.
use super::super::containers::{INSIGHTS_PROFILE, compose, up};
use super::super::files::{INSIGHTS, SETTINGS, VERSION_FILE, insights_on, prepare, setting};
use super::super::runtime::{Found, runtime};
use super::super::{Host, progress, selection};
use super::{Outcome, Response};
use crate::AppError;
use std::time::{Duration, Instant};

const ASK: Duration = Duration::from_mins(1);
const REMOVE: Duration = Duration::from_mins(5);

/// Whether the settings of the service here leave the runtime off.
pub(super) fn off(host: &Host) -> bool {
    std::fs::read_to_string(host.directory.join(SETTINGS))
        .is_ok_and(|settings| !insights_on(&settings))
}

/// The settings of a service this release started, or why its runtime
/// cannot be turned on or off yet.
fn current(host: &Host, again: &str) -> Result<String, AppError> {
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

/// Save the choice in the settings, which are written again whole, as a
/// start writes them; the runtime the service was set up with stays.
async fn choose(host: &Host, settings: &str, on: bool) -> Result<(), AppError> {
    let chosen = format!("{settings}{INSIGHTS}={}\n", if on { "on" } else { "off" });
    crate::platform::write_private(&host.directory.join(SETTINGS), &chosen, 0o600)
        .map_err(AppError::io)?;
    prepare(host, env!("CARGO_PKG_VERSION"), selection::saved(settings)).await?;
    Ok(())
}

/// The stack's services that are running.
async fn running(host: &Host, found: &Found) -> Result<Vec<String>, AppError> {
    let listed = crate::platform::process::run(
        &found.program,
        &compose(
            &host.directory,
            true,
            &["ps", "--services", "--status", "running"],
        ),
        &host.directory,
        false,
        ASK,
    )
    .await?;
    if !listed.success {
        return Err(AppError::shared(format!(
            "{} did not say which of the Mash service's containers run. Nothing was changed.",
            found.runtime.name()
        )));
    }
    Ok(String::from_utf8_lossy(&listed.output)
        .lines()
        .map(|line| line.trim().to_owned())
        .collect())
}

/// Bring the running stack up again as the settings now say: the runtime
/// started or not, and the server told where it is or that it has none.
async fn apply(host: &Host, found: &Found, on: bool, again: &str) -> Result<(), AppError> {
    use std::io::IsTerminal as _;
    let display = progress::Display::new(std::io::stderr(), std::io::stderr().is_terminal());
    up(host, found, on, display, Instant::now(), again).await
}

/// The runtime's image as the settings name it.
fn image(settings: &str) -> Option<String> {
    setting(settings, "MASH_INSIGHTS_IMAGE").map(str::to_owned)
}

async fn image_bytes(host: &Host, found: &Found, image: &str) -> u64 {
    let arguments = ["image", "inspect", "--format", "{{.Size}}", image].map(Into::into);
    crate::platform::process::run(&found.program, &arguments, &host.directory, false, ASK)
        .await
        .ok()
        .filter(|inspected| inspected.success)
        .and_then(|inspected| {
            String::from_utf8_lossy(&inspected.output)
                .trim()
                .parse()
                .ok()
        })
        .unwrap_or(0)
}

/// Turn the runtime on, and start it when the service is running.
pub(super) async fn install(host: &Host) -> Result<Response, AppError> {
    const AGAIN: &str = "mash insights install";
    let began = Instant::now();
    let settings = current(host, AGAIN)?;
    let found = runtime(host, AGAIN, selection::saved(&settings)).await?;
    let running = running(host, &found).await?;
    let was_on = insights_on(&settings);
    let service_runs = running.iter().any(|name| name == "mash");
    let runtime_runs = running.iter().any(|name| name == INSIGHTS_PROFILE);
    if !was_on {
        choose(host, &settings, true).await?;
    }
    let outcome = match (was_on, service_runs && !runtime_runs) {
        (false, _) => Outcome::Installed,
        (true, true) => Outcome::Repaired,
        (true, false) => Outcome::Current,
    };
    let restarted = service_runs && outcome != Outcome::Current;
    if restarted {
        eprintln!("Starting the Mash Insights runtime. The first start downloads its image.");
        apply(host, &found, true, AGAIN).await?;
    } else if !service_runs {
        eprintln!(
            "The Mash service is not running; `mash services start` starts it with the Mash Insights runtime."
        );
    }
    let settings = std::fs::read_to_string(host.directory.join(SETTINGS)).map_err(AppError::io)?;
    let environment_bytes = match image(&settings) {
        Some(image) => image_bytes(host, &found, &image).await,
        None => 0,
    };
    Ok(Response {
        outcome,
        environment_bytes,
        restarted,
        elapsed_ms: mash_model::progress::milliseconds(began),
        ..Response::included()
    })
}

/// Turn the runtime off: remove its container and image, and have a
/// running service go on without it. Its saved reports stay in their volume.
pub(super) async fn uninstall(host: &Host) -> Result<Response, AppError> {
    const AGAIN: &str = "mash insights uninstall";
    let began = Instant::now();
    let previous = std::fs::read_to_string(host.directory.join(SETTINGS)).map_err(AppError::io)?;
    if !insights_on(&previous) {
        return Ok(Response::included());
    }
    let settings = current(host, AGAIN)?;
    let found = runtime(host, AGAIN, selection::saved(&settings)).await?;
    let service_runs = running(host, &found)
        .await?
        .iter()
        .any(|name| name == "mash");
    // First off in the settings, so whatever starts next runs without it.
    choose(host, &settings, false).await?;
    let removed = crate::platform::process::run(
        &found.program,
        &compose(
            &host.directory,
            true,
            &["rm", "--stop", "--force", INSIGHTS_PROFILE],
        ),
        &host.directory,
        true,
        REMOVE,
    )
    .await?;
    if !removed.success {
        return Err(AppError::shared(format!(
            "The Mash Insights runtime is turned off in {}, and its container was not removed; {} said why above. Run `{AGAIN}` again.",
            host.directory.join(SETTINGS).display(),
            found.runtime.name()
        )));
    }
    if service_runs {
        apply(host, &found, false, AGAIN).await?;
    }
    // An image that was never downloaded, because the service did not run
    // while the runtime was on, has nothing to remove.
    let mut environment_bytes = 0;
    if let Some(image) = image(&settings) {
        let bytes = image_bytes(host, &found, &image).await;
        if bytes > 0 {
            let arguments = ["image", "rm", image.as_str()].map(Into::into);
            let run = crate::platform::process::run(
                &found.program,
                &arguments,
                &host.directory,
                false,
                REMOVE,
            );
            if run.await.is_ok_and(|completed| completed.success) {
                environment_bytes = bytes;
            } else {
                eprintln!(
                    "The runtime's image {image} was not removed; `{} image rm {image}` removes it.",
                    found.runtime.program()
                );
            }
        }
    }
    Ok(Response {
        outcome: Outcome::Removed,
        environment_bytes,
        restarted: service_runs,
        elapsed_ms: mash_model::progress::milliseconds(began),
        ..Response::included()
    })
}

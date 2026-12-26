//! The Mash service in containers: Docker or Podman runs the Compose stack
//! `mash services start` wrote into the service's directory.
use super::files::{Prepared, SETTINGS, prepare};
use super::runtime::{Found, Runtime, runtime};
use super::{Host, StartOutcome, progress};
use crate::AppError;
use std::{ffi::OsString, path::Path, time::Duration};

/// What Compose said during the last start.
const LOG_FILE: &str = "start.log";
#[cfg(all(test, unix))]
mod tests;
/// Said once, on the first start after a release through 0.4.
pub(super) const NEW_DATABASE: &str = "This release keeps history in a new PostgreSQL database, which starts empty. The history the earlier release indexed is untouched in its own volumes (`mash_postgres` and `mash_qdrant`), which this release does not read. Run `mash index` to index your agents' histories again. To bring saved notes across, or to remove the old volumes, see https://ragabond.ai/upgrades/#upgrade-from-mash-04";
const START: Duration = Duration::from_mins(30);

/// Old bundles are already overwritten on upgrade. The fixed overlay is
/// restricted to quiescing/removing the historical writer, never starting it.
fn retired_compose(directory: &Path, rest: &[&str]) -> Result<Vec<OsString>, AppError> {
    if !matches!(rest.first(), Some(&"stop" | &"rm")) {
        return Err(AppError::internal(
            "historical container maintenance only stops or removes",
        ));
    }
    let path = directory.join("retire-insights.yaml");
    crate::platform::write_private(
        &path,
        include_str!("../../../deployment/compose/retire-insights.yaml"),
        0o600,
    )
    .map_err(AppError::io)?;
    let mut arguments = compose(directory, &[]);
    arguments.extend([
        "--file".into(),
        path.into(),
        "--profile".into(),
        "maintenance".into(),
    ]);
    arguments.extend(rest.iter().map(Into::into));
    Ok(arguments)
}
/// A command against the installed three-service stack.
pub(super) fn compose(directory: &Path, rest: &[&str]) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = vec![
        "compose".into(),
        "--project-directory".into(),
        directory.into(),
        "--file".into(),
        directory.join("compose.yaml").into(),
    ];
    arguments.extend(rest.iter().map(Into::into));
    arguments
}

/// Start the service in containers: with `only` that runtime, else the
/// first that answers, which `save` records in the settings.
pub(super) async fn start(
    host: &Host,
    only: Option<Runtime>,
    save: bool,
    again: &str,
    began: std::time::Instant,
) -> Result<(StartOutcome, Runtime, String), AppError> {
    use std::io::IsTerminal as _;
    let version = env!("CARGO_PKG_VERSION");
    eprintln!(
        "Starting the Mash service {version} on this computer. The first start downloads its images, about 0.6 GB."
    );
    let mut display = progress::Display::new(std::io::stderr(), std::io::stderr().is_terminal());
    display.doing(1, "Checking for Docker or Podman");
    let found = runtime(host, again, only).await?;
    display.did(
        1,
        &format!("{} with Compose answers", found.runtime.name()),
        began.elapsed(),
    );
    let Prepared {
        outcome,
        settings,
        new_database,
    } = prepare(host, version, save.then_some(found.runtime)).await?;
    up(host, &found, display, began, again).await?;
    if new_database {
        eprintln!("{NEW_DATABASE}");
    }
    Ok((outcome, found.runtime, settings))
}

/// Bring the three-service stack up and wait until it is healthy.
pub(super) async fn up(
    host: &Host,
    found: &Found,
    mut display: progress::Display<std::io::Stderr>,
    began: std::time::Instant,
    again: &str,
) -> Result<(), AppError> {
    report_ownership(host, found).await?;
    let Found {
        runtime,
        program,
        events,
    } = found;
    let up = [
        "up",
        "--detach",
        "--wait",
        "--wait-timeout",
        "900",
        "--remove-orphans",
        "postgres",
        "qdrant",
        "mash",
    ];
    let said = if *events {
        let mut arguments = compose(&host.directory, &up);
        arguments.splice(1..1, ["--progress".into(), "json".into()]);
        let started =
            crate::platform::process::watch(program, &arguments, &host.directory, START, |line| {
                display.event(line, began.elapsed());
            })
            .await?;
        let progress = display.finish(started.success, began.elapsed());
        let log = host.directory.join(LOG_FILE);
        let _ = crate::platform::write_private(&log, progress.log(), 0o600);
        (!started.success).then(|| {
            format!(
                "{} Compose's output is in {}.",
                progress
                    .failure()
                    .map_or_else(String::new, |failure| format!(
                        "{} said: {failure}.",
                        runtime.name()
                    )),
                log.display()
            )
        })
    } else {
        // A Compose without the events format shows its own output.
        let arguments = compose(&host.directory, &up);
        let started =
            crate::platform::process::run(program, &arguments, &host.directory, true, START)
                .await?;
        (!started.success).then(|| format!("{} said why above.", runtime.name()))
    };
    match said {
        None => Ok(()),
        Some(said) => Err(AppError::shared(format!(
            "The Mash service did not start. {} If another program uses its port, set MASH_PORT in {settings} and run `{again}` again. Nothing was deleted.",
            said.trim_start(),
            settings = host.directory.join(SETTINGS).display(),
        ))),
    }
}

/// Stop both report writers before the fixed-volume, isolated maintenance job.
/// No later `up` runs on a failed or ambiguous handoff.
async fn report_ownership(host: &Host, found: &Found) -> Result<(), AppError> {
    for arguments in [
        retired_compose(&host.directory, &["stop", "mash", "insights"])?,
        retired_compose(&host.directory, &["rm", "--force", "insights"])?,
        compose(
            &host.directory,
            &[
                "--profile",
                "maintenance",
                "run",
                "--rm",
                "--no-deps",
                "insights-ownership",
            ],
        ),
    ] {
        let result = crate::platform::process::run(
            &found.program,
            &arguments,
            &host.directory,
            true,
            Duration::from_secs(150),
        )
        .await?;
        if !result.success {
            return Err(AppError::shared(
                "Saved-report ownership handoff did not finish. Mash and Insights have not been restarted. Inspect the maintenance output, then run `mash services start` again; saved reports and paid scores are kept.",
            ));
        }
    }
    Ok(())
}

/// Remove the service's containers and network. Its volumes, which hold the
/// history, stay. `only` is the runtime the service was set up with.
pub(super) async fn remove(host: &Host, only: Option<Runtime>) -> Result<(), AppError> {
    let Found {
        runtime, program, ..
    } = runtime(host, "mash uninstall", only).await?;
    let removed = crate::platform::process::run(
        &program,
        &compose(&host.directory, &["down", "--remove-orphans"]),
        &host.directory,
        true,
        Duration::from_mins(5),
    )
    .await?;
    if removed.success {
        Ok(())
    } else {
        Err(AppError::shared(format!(
            "The Mash service's containers were not removed; {} said why above.",
            runtime.name()
        )))
    }
}

/// Stop the service's containers. Its data and settings stay.
pub(super) async fn stop(host: &Host, only: Option<Runtime>) -> Result<(), AppError> {
    let Found {
        runtime, program, ..
    } = runtime(host, "mash services stop", only).await?;
    let stopped = crate::platform::process::run(
        &program,
        &retired_compose(
            &host.directory,
            &["stop", "mash", "insights", "postgres", "qdrant"],
        )?,
        &host.directory,
        true,
        Duration::from_mins(5),
    )
    .await?;
    if stopped.success {
        Ok(())
    } else {
        Err(AppError::shared(format!(
            "The Mash service did not stop; {} said why above.",
            runtime.name()
        )))
    }
}

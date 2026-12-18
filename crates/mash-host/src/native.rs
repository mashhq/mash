//! The Mash service without a container runtime: `PostgreSQL`, Qdrant and
//! the Mash server as ordinary processes of this user, under one owner
//! process. `PostgreSQL` and Qdrant are pinned builds downloaded once by
//! `mash services start` and verified; the server is the `mash-server` beside
//! this `mash`. Everything lives under `native` in the service's directory.
use super::files::{Prepared, prepare, setting};
use super::progress::Display;
use super::runtime::Runtime;
use super::{Host, StartOutcome, TOKEN};
use crate::AppError;
use std::time::Instant;

mod children;
mod cluster;
mod database;
mod deployment;
mod entry;
mod install;
mod launch;
mod layout;
mod owner;
mod preparation;
mod refusal;
mod release;
mod search;
mod shutdown;
mod state;
#[cfg(test)]
mod tests;
mod upgrade;

pub use entry::entry;
pub use launch::ARGUMENT;
pub(super) use layout::Layout;
use preparation::{answer, history_database, programs};
use release::Program;
use state::State;

/// The numbered steps of a native start.
const STEPS: u8 = 5;
/// Only one start prepares the service at a time.
fn start_lock(layout: &Layout) -> Result<mash_model::file_lock::FileLock, AppError> {
    let lock = start_lock_unchecked(layout)?;
    deployment::restore::unblocked(layout)?;
    Ok(lock)
}

/// Rollback finalization checks the blocker while holding this same lock.
fn start_lock_unchecked(layout: &Layout) -> Result<mash_model::file_lock::FileLock, AppError> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    crate::platform::private_file(&mut options);
    let file = options
        .open(layout.root.join("start.lock"))
        .map_err(AppError::io)?;
    mash_model::file_lock::FileLock::try_exclusive(file)
        .map_err(AppError::io)?
        .ok_or_else(|| {
            AppError::conflict(
                "Another `mash services start` is setting the Mash service up on this computer. Wait for it to finish.",
            )
        })
}

/// Set the service up if it is not, bring it to this release, and start it.
/// Returns what kind of start it was and the settings as written.
pub(super) async fn start(
    host: &Host,
    again: &str,
    began: Instant,
) -> Result<(StartOutcome, String), AppError> {
    use std::io::IsTerminal as _;
    let version = env!("CARGO_PKG_VERSION");
    eprintln!(
        "Starting the Mash service {version} on this computer, without containers. The first start downloads PostgreSQL and Qdrant, {}; they take {} on disk.",
        super::sizes::SERVICE_DOWNLOAD,
        super::sizes::SERVICE_DISK
    );
    let steps = STEPS;
    let mut display =
        Display::with_steps(std::io::stderr(), std::io::stderr().is_terminal(), steps);
    display.doing(1, "Checking this computer");
    if !host.server_program.is_file() {
        return Err(AppError::configuration(format!(
            "The Mash service runs `mash-server`, which belongs beside `mash`, and {} is not there. Install Mash again from its release, which holds both, then run `{again}` again. Nothing was set up.",
            host.server_program.display()
        )));
    }
    let layout = Layout::new(&host.directory);
    crate::platform::durable::directory(&layout.root).map_err(AppError::io)?;
    let lock = start_lock(&layout)?;
    layout.create().map_err(AppError::io)?;
    display.did(1, "This computer can run the service", began.elapsed());
    programs(host, &layout, &mut display, steps, began).await?;

    let Prepared {
        outcome, settings, ..
    } = prepare(host, version, Some(Runtime::Native)).await?;
    let ports = children::ports(&settings)?;
    // An owner from this release with these ports and all its programs, and
    // the annotation the node now asks for, is left running; any other is
    // stopped first, and a new one started in its place, which also tries
    // again a program the old one gave up on.
    // An upgrade of the history database a stopped start left unfinished
    // is finished first, with the owner stopped.
    let current = !upgrade::pending(&layout)
        && launch::running(&layout)
        && State::read(&layout).is_some_and(|state| state.reusable(version, ports))
        && super::annotation::kept(&layout.server_config(), (host.annotation)().as_ref());
    if !current {
        launch::stop(host, &layout).await?;
    }
    let earlier = if current {
        None
    } else {
        State::read(&layout).map(|state| state.pid)
    };
    let secret = |name: &str| {
        setting(&settings, name)
            .ok_or_else(|| AppError::internal(format!("the service settings hold no {name}")))
    };
    let database = database::Database {
        layout: &layout,
        program: layout.programs().join(Program::Postgres.directory()),
        port: ports.postgres,
        password: secret("MASH_POSTGRES_PASSWORD")?,
        reader_password: secret("MASH_ANALYTICS_POSTGRES_PASSWORD")?,
    };
    let upgraded = if current {
        display.did(3, "The history database is in place", began.elapsed());
        None
    } else {
        history_database(&database, &mut display, began).await?
    };
    if current {
        display.did(steps - 1, "The service is already running", began.elapsed());
    } else {
        display.doing(steps - 1, "Starting PostgreSQL, Qdrant and the Mash server");
        let started = match launch::start(host, &layout).await? {
            Some(name) => format!("Started the service as the user service {name}"),
            None => "Started the service".to_owned(),
        };
        display.did(steps - 1, &started, began.elapsed());
    }
    display.doing(steps, "Waiting for the server to answer");
    answer(host, &layout, secret(TOKEN)?, again, earlier).await?;
    display.did(steps, "The server answers", began.elapsed());
    display.finish(true, began.elapsed());
    if let Some(upgrade) = upgraded {
        eprintln!("{}", upgrade::told(&upgrade.finish(&layout, true)?));
    }
    if let Some(note) = launch::lingering_note(host).await {
        eprintln!("{note} Run `{}`.", launch::ENABLE_LINGERING);
    }
    // Programs an earlier release pinned are not needed once this one runs.
    install::remove_others(&layout.programs());
    drop(lock);
    Ok((outcome, settings))
}

/// Stop the owner and, with it, the programs. Data and settings stay.
pub(super) async fn stop(host: &Host) -> Result<(), AppError> {
    launch::stop(host, &Layout::new(&host.directory))
        .await
        .map(|_| ())
}

/// For `mash uninstall`: stop the service, remove its registration with the
/// user's service manager and the downloaded programs. The data directory,
/// which holds the history, and the settings stay.
pub(super) async fn remove(host: &Host) -> Result<(), AppError> {
    let layout = Layout::new(&host.directory);
    launch::stop(host, &layout).await?;
    let programs = layout.programs();
    crate::blocking(move || match std::fs::remove_dir_all(programs) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(AppError::io(error)),
        _ => Ok(()),
    })
    .await
}

/// For `mash doctor`: a note about lingering and the command that turns it
/// on, where the service stops at logout.
pub(super) async fn lingering(host: &Host) -> Option<(String, &'static str)> {
    Some((
        launch::lingering_note(host).await?,
        launch::ENABLE_LINGERING,
    ))
}

/// What `mash doctor` adds about a service that does not answer: the
/// program its owner gave up on, when there is one.
pub(super) fn diagnosis(host: &Host) -> Option<String> {
    let layout = Layout::new(&host.directory);
    let (child, error) = State::read(&layout)
        .filter(|_| launch::running(&layout))?
        .failure()?;
    Some(format!("{} {error}.", child.title()))
}

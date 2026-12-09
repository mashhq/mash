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
use std::path::Path;
use std::time::{Duration, Instant};

mod children;
mod database;
mod install;
mod launch;
mod layout;
mod owner;
mod release;
mod state;
#[cfg(test)]
mod tests;

pub use launch::ARGUMENT;
pub(super) use layout::Layout;
use release::Program;
use state::State;

/// The numbered steps of a start.
const STEPS: u8 = 5;
/// How long the server has to answer once the owner runs. It waits a minute
/// for the database by itself, and its first start creates the schema.
const ANSWER: Duration = Duration::from_mins(10);
const POLL: Duration = Duration::from_millis(300);

fn megabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

/// Download the pinned programs that are not here yet.
async fn programs(
    host: &Host,
    layout: &Layout,
    display: &mut Display<std::io::Stderr>,
    began: Instant,
) -> Result<(), AppError> {
    let sources = install::Source::pinned(host.platform)
        .ok_or_else(|| AppError::internal("no pinned programs for this platform"))?;
    let programs = layout.programs();
    install::remove_staging(&programs);
    let titles = sources
        .iter()
        .map(|source| source.program.title())
        .collect::<Vec<_>>()
        .join(" and ");
    let missing: Vec<_> = sources
        .iter()
        .filter(|source| !source.installed(&programs))
        .collect();
    if missing.is_empty() {
        display.did(2, &format!("{titles} already downloaded"), began.elapsed());
        return Ok(());
    }
    let total: u64 = missing.iter().map(|source| source.asset.size).sum();
    display.note(&format!(
        "[2/{STEPS}] Downloading {titles}, {} MB",
        megabytes(total)
    ));
    let mut before = 0;
    for source in missing {
        let mut received = |bytes: u64| {
            display.doing(
                2,
                &format!(
                    "Downloading {titles}: {} of {} MB",
                    megabytes(before + bytes),
                    megabytes(total)
                ),
            );
        };
        source.install(&programs, &mut received).await?;
        before += source.asset.size;
    }
    runs(&programs).await?;
    display.did(
        2,
        &format!("Downloaded {titles}, {} MB", megabytes(total)),
        began.elapsed(),
    );
    Ok(())
}

/// Whether the pinned `PostgreSQL` runs on this system at all, before
/// anything is set up with it.
async fn runs(programs: &Path) -> Result<(), AppError> {
    let postgres = programs
        .join(Program::Postgres.directory())
        .join("bin/postgres");
    let arguments = [std::ffi::OsString::from("--version")];
    let ran = crate::platform::process::run(
        &postgres,
        &arguments,
        programs,
        false,
        Duration::from_secs(20),
    )
    .await;
    if ran.is_ok_and(|completed| completed.success) {
        return Ok(());
    }
    Err(AppError::configuration(format!(
        "{} was downloaded and does not run on this system. Nothing was set up. Run the service in containers instead with `mash services start --runtime docker`, and report this.",
        Program::Postgres.title()
    )))
}

/// Only one start prepares the service at a time.
fn start_lock(layout: &Layout) -> Result<mash_model::file_lock::FileLock, AppError> {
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

/// Wait until the server answers this machine's token, or the owner says
/// why it will not. `earlier` is the owner the state file named before this
/// start launched one: a server that owner left running may still answer,
/// and the new owner stops it before it starts its own.
async fn answer(
    host: &Host,
    layout: &Layout,
    token: &str,
    again: &str,
    earlier: Option<u32>,
) -> Result<(), AppError> {
    let server = super::local_connection(host)
        .ok_or_else(|| AppError::internal("the service settings were not written"))?;
    let began = Instant::now();
    let logs = layout.logs();
    loop {
        let state = State::read(layout).filter(|state| Some(state.pid) != earlier);
        let started = state.as_ref().is_some_and(|state| {
            state
                .child(state::Child::Server)
                .is_some_and(|server| server.phase == state::Phase::Running)
        });
        let asked = crate::shared::client::freshness_with_token(&server, token);
        if started
            && matches!(
                tokio::time::timeout(Duration::from_secs(5), asked).await,
                Ok(Ok(_))
            )
        {
            return Ok(());
        }
        let said = if let Some((child, error)) = state.and_then(|state| state.failure()) {
            Some(format!("{} {error}.", child.title()))
        } else if began.elapsed() > Duration::from_secs(5) && !launch::running(layout) {
            Some(format!(
                "Its owner process stopped; what it said is in {}.",
                layout.log("owner").display()
            ))
        } else if began.elapsed() > ANSWER {
            Some(format!(
                "The server did not answer at {} within {} minutes; the programs' output is in {}.",
                server.api_url,
                ANSWER.as_secs() / 60,
                logs.display()
            ))
        } else {
            None
        };
        if let Some(said) = said {
            return Err(AppError::shared(format!(
                "The Mash service did not start. {said} If another program uses its port, set MASH_PORT in {} and run `{again}` again. Nothing was deleted.",
                host.directory.join(super::SETTINGS).display(),
            )));
        }
        tokio::time::sleep(POLL).await;
    }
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
        "Starting the Mash service {version} on this computer, without containers. The first start downloads PostgreSQL and Qdrant, about 140 MB on Linux and 120 MB on macOS."
    );
    let mut display =
        Display::with_steps(std::io::stderr(), std::io::stderr().is_terminal(), STEPS);
    display.doing(1, "Checking this computer");
    if !host.server_program.is_file() {
        return Err(AppError::configuration(format!(
            "The Mash service runs `mash-server`, which belongs beside `mash`, and {} is not there. Install Mash again from its release, which holds both, then run `{again}` again. Nothing was set up.",
            host.server_program.display()
        )));
    }
    let layout = Layout::new(&host.directory);
    layout.create().map_err(AppError::io)?;
    let lock = start_lock(&layout)?;
    display.did(1, "This computer can run the service", began.elapsed());
    programs(host, &layout, &mut display, began).await?;

    let Prepared {
        outcome, settings, ..
    } = prepare(host, version, Some(Runtime::Native)).await?;
    let ports = children::ports(&settings)?;
    // An owner from this release with these ports and all its programs is
    // left running; any other is stopped first, and a new one started in
    // its place, which also tries again a program the old one gave up on.
    let current = launch::running(&layout)
        && State::read(&layout).is_some_and(|state| {
            state.version == version && state.ports == ports && state.failure().is_none()
        });
    if !current {
        launch::stop(host, &layout).await?;
    }
    let earlier = if current {
        None
    } else {
        State::read(&layout).map(|state| state.pid)
    };
    display.doing(3, "Preparing the history database");
    let secret = |name: &str| {
        setting(&settings, name)
            .ok_or_else(|| AppError::internal(format!("the service settings hold no {name}")))
    };
    let created = database::Database {
        layout: &layout,
        program: layout.programs().join(Program::Postgres.directory()),
        port: ports.postgres,
        password: secret("MASH_POSTGRES_PASSWORD")?,
        reader_password: secret("MASH_ANALYTICS_POSTGRES_PASSWORD")?,
    };
    let created = if current {
        false
    } else {
        created.prepare().await?
    };
    display.did(
        3,
        if created {
            "Created the history database"
        } else {
            "The history database is in place"
        },
        began.elapsed(),
    );
    if current {
        display.did(4, "The service is already running", began.elapsed());
    } else {
        display.doing(4, "Starting PostgreSQL, Qdrant and the Mash server");
        let started = match launch::start(host, &layout).await? {
            Some(name) => format!("Started the service as the user service {name}"),
            None => "Started the service".to_owned(),
        };
        display.did(4, &started, began.elapsed());
    }
    display.doing(5, "Waiting for the server to answer");
    answer(host, &layout, secret(TOKEN)?, again, earlier).await?;
    display.did(5, "The server answers", began.elapsed());
    display.finish(true, began.elapsed());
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

/// Runs the owner when the process arguments ask for one. `None` means the
/// arguments are an ordinary command line.
pub fn entry(args: impl IntoIterator<Item = std::ffi::OsString>) -> Option<i32> {
    let mut args = args.into_iter().skip(1);
    if args.next()? != ARGUMENT {
        return None;
    }
    let directory = std::path::PathBuf::from(args.next()?);
    crate::platform::daemon::own_session();
    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        return Some(1);
    };
    Some(match runtime.block_on(own(&directory)) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("mash service: {}", error.error.message);
            1
        }
    })
}

/// The owner's whole life: read the settings, run the programs, and stop
/// them when this process is told to stop.
async fn own(directory: &Path) -> Result<(), AppError> {
    let settings = std::fs::read_to_string(directory.join(super::SETTINGS)).map_err(|error| {
        AppError::configuration(format!(
            "The service's settings in {} could not be read ({error}). Run `mash services start`.",
            directory.display()
        ))
    })?;
    let server = Host::server_program().ok_or_else(|| {
        AppError::configuration("cannot find the `mash-server` beside this `mash`")
    })?;
    if !server.is_file() {
        return Err(AppError::configuration(format!(
            "The Mash service runs `mash-server`, which belongs beside `mash`, and {} is not there.",
            server.display()
        )));
    }
    let layout = Layout::new(directory);
    layout.create().map_err(AppError::io)?;
    // Refused here too: at login the owner starts without `services start`.
    database::existing(&layout)?;
    let plan = children::plan(&layout, &settings, &server, env!("CARGO_PKG_VERSION"))?;
    crate::platform::write_private(
        &layout.server_config(),
        &children::server_config(&layout, &settings)?,
        0o600,
    )
    .map_err(AppError::io)?;
    let stopped = async {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut terminate), Ok(mut interrupt)) = (
            signal(SignalKind::terminate()),
            signal(SignalKind::interrupt()),
        ) else {
            return std::future::pending().await;
        };
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    };
    owner::run(plan, owner::Policy::default(), stopped).await
}

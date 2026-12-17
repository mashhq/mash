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
mod cluster;
mod database;
mod deployment;
mod entry;
mod insights;
mod install;
mod launch;
mod layout;
mod owner;
mod refusal;
mod release;
mod search;
mod shutdown;
mod state;
#[cfg(test)]
mod tests;
mod upgrade;

pub use entry::entry;
pub(super) use insights::{install as insights_install, uninstall as insights_uninstall};
pub use launch::ARGUMENT;
pub(super) use layout::Layout;
use release::Program;
use state::State;

/// The numbered steps of a start; one more when it rebuilds the Insights
/// runtime an earlier release installed.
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
    steps: u8,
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
        "[2/{steps}] Downloading {titles}, {} MB",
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

/// Build the Insights runtime again for this release, as step 4 of a start
/// that found an earlier release's. Returns why it could not, when it could
/// not: the service then starts without the runtime.
async fn rebuild_runtime(
    host: &Host,
    layout: &Layout,
    display: &mut Display<std::io::Stderr>,
    steps: u8,
    began: Instant,
) -> Option<String> {
    let doing = "Rebuilding the Mash Insights runtime for this release";
    display.note(&format!("[4/{steps}] {doing}; this takes a few minutes"));
    display.doing(4, doing);
    let mut progress = |what: String| display.doing(4, &format!("{doing}: {what}"));
    let rebuilt = insights::rebuild(host, layout, &mut progress).await;
    match rebuilt {
        Ok(()) => {
            display.did(4, "Rebuilt the Mash Insights runtime", began.elapsed());
            None
        }
        Err(error) => {
            display.did(
                4,
                "The Mash Insights runtime was not rebuilt; the service starts without it",
                began.elapsed(),
            );
            Some(error.error.message)
        }
    }
}

/// Step 3: upgrade the history database when an earlier major version of
/// `PostgreSQL` wrote it, or create it when there is none. Returns the
/// upgrade, which ends once the server answers on the upgraded database.
async fn history_database(
    database: &database::Database<'_>,
    display: &mut Display<std::io::Stderr>,
    began: Instant,
) -> Result<Option<upgrade::Upgrade>, AppError> {
    display.doing(3, "Preparing the history database");
    let job = upgrade::Job {
        layout: database.layout,
        program: database.program.clone(),
        build: release::POSTGRES_VERSION,
        port: database.port,
        password: database.password,
        reader_password: database.reader_password,
        hooks: upgrade::Hooks::default(),
    };
    let mut progress =
        |what: &str| display.doing(3, &format!("Upgrading the history database: {what}"));
    let upgraded = job.run(&mut progress).await?;
    let created = database.prepare().await?;
    display.did(
        3,
        match (&upgraded, created) {
            (Some(_), _) => "Upgraded the history database",
            (None, true) => "Created the history database",
            (None, false) => "The history database is in place",
        },
        began.elapsed(),
    );
    Ok(upgraded)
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
    // A start is the upgrade of the whole service: a runtime an earlier
    // release installed is built again for this one, as a step of its own.
    let rebuild = insights::outdated(&Layout::new(&host.directory));
    let steps = STEPS + u8::from(rebuild);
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
    layout.create().map_err(AppError::io)?;
    let lock = start_lock(&layout)?;
    display.did(1, "This computer can run the service", began.elapsed());
    programs(host, &layout, &mut display, steps, began).await?;

    let Prepared {
        outcome, settings, ..
    } = prepare(host, version, Some(Runtime::Native)).await?;
    let ports = children::ports(&settings, insights::installed(&layout).is_some())?;
    // An owner from this release with these ports and all its programs, and
    // the annotation the node now asks for, is left running; any other is
    // stopped first, and a new one started in
    // its place, which also tries again a program the old one gave up on
    // and runs the Insights runtime if that was installed meanwhile.
    // An upgrade of the history database a stopped start left unfinished
    // is finished first, with the owner stopped.
    let current = !upgrade::pending(&layout)
        && launch::running(&layout)
        && State::read(&layout).is_some_and(|state| {
            state.version == version && state.ports == ports && state.failure().is_none()
        })
        && super::annotation::kept(&layout.server_config(), (host.annotation)().as_ref())
        && !rebuild;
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
    let without_runtime = if rebuild {
        rebuild_runtime(host, &layout, &mut display, steps, began).await
    } else {
        None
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
    if let Some(why) = without_runtime {
        eprintln!(
            "The service runs without the Mash Insights runtime, which could not be rebuilt for this release. {why}\nRun `mash insights install` to install it again."
        );
    }
    if let Some(note) = launch::lingering_note(host).await {
        eprintln!("{note} Run `{}`.", launch::ENABLE_LINGERING);
    }
    // Programs an earlier release pinned are not needed once this one runs.
    install::remove_others(&layout.programs());
    drop(lock);
    Ok((outcome, settings))
}

/// Stop the owner and start one again, for a change in what it runs, and
/// wait until the server answers.
async fn restart(
    host: &Host,
    layout: &Layout,
    settings: &str,
    again: &str,
) -> Result<(), AppError> {
    let earlier = State::read(layout).map(|state| state.pid);
    launch::stop(host, layout).await?;
    launch::start(host, layout).await?;
    let token = setting(settings, TOKEN)
        .ok_or_else(|| AppError::internal("the service settings hold no machine token"))?;
    answer(host, layout, token, again, earlier).await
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
    crate::blocking(move || {
        // The Insights runtime's environment goes with the programs it was
        // built with; its saved reports are data and stay.
        insights::remove_files(&layout);
        match std::fs::remove_dir_all(programs) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(AppError::io(error)),
            _ => Ok(()),
        }
    })
    .await
}

/// For `mash doctor`: what there is to say about the Insights runtime here.
pub(super) fn insights_note(host: &Host) -> Option<(&'static str, bool)> {
    insights::note(&Layout::new(&host.directory))
}

/// Whether no Insights runtime is installed in the service here.
pub(super) fn insights_missing(host: &Host) -> bool {
    insights::installed(&Layout::new(&host.directory)).is_none()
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

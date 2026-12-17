//! Program installation, database preparation and bounded startup observation.
use super::{
    database, insights, install, launch,
    layout::Layout,
    release::{self, Program},
    state::{self, State},
    upgrade,
};
use crate::{AppError, Host, progress::Display};
use std::{
    path::Path,
    time::{Duration, Instant},
};

/// How long the server has to answer once the owner runs. It waits a minute
/// for the database by itself, and its first start creates the schema.
const ANSWER: Duration = Duration::from_mins(10);
const POLL: Duration = Duration::from_millis(300);

fn megabytes(bytes: u64) -> u64 {
    bytes.div_ceil(1_000_000)
}

/// Download the pinned programs that are not here yet.
pub(super) async fn programs(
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

/// Wait until the server answers this machine's token, or the owner says
/// why it will not. `earlier` is the owner the state file named before this
/// start launched one: a server that owner left running may still answer,
/// and the new owner stops it before it starts its own.
pub(super) async fn answer(
    host: &Host,
    layout: &Layout,
    token: &str,
    again: &str,
    earlier: Option<u32>,
) -> Result<(), AppError> {
    let server = crate::local_connection(host)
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
                host.directory.join(crate::SETTINGS).display(),
            )));
        }
        tokio::time::sleep(POLL).await;
    }
}

/// Build the Insights runtime again for this release, as step 4 of a start
/// that found an earlier release's. Returns why it could not, when it could
/// not: the service then starts without the runtime.
pub(super) async fn rebuild_runtime(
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
pub(super) async fn history_database(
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

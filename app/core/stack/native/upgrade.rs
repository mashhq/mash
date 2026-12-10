//! Moving the history database to the `PostgreSQL` major version a new
//! release pins, in place, as part of `mash services start`: a backup with
//! `pg_dump` first, then `pg_upgrade --link` with the earlier and the new
//! pinned builds side by side under `programs`, a check that the upgraded
//! database holds what the earlier one did, and a receipt.
//!
//! The point of no return is the exchange of the two data directories
//! ([`Step::Switching`]). Until then the earlier database stays in its place
//! and, as `pg_upgrade` documents for `--link`, can be started again once
//! its control file has its name back, because the upgraded one was never
//! started outside `pg_upgrade`: a start interrupted before it puts the
//! earlier one back and begins again, reusing a backup that still matches.
//! From the exchange on, the service's own start may run the upgraded
//! database at any time, which writes to files the earlier one shares, so
//! an interrupted start only goes forward, and the earlier directory is
//! kept aside, marked, and refused if it is ever put back.
use super::cluster::{Purpose, Tools};
use super::database::{self, Found};
use super::layout::Layout;
use crate::AppError;
use std::path::{Path, PathBuf};

mod record;
mod steps;
#[cfg(test)]
mod tests;

use record::Contents;
pub(in crate::core::stack) use record::{Receipt, Step, Upgrade, pending};

/// What the upgrade's tools say.
const LOG: &str = "upgrade";

/// Settings the service gives the analytics reader, applied again to the
/// upgraded database: `pg_upgrade` carries roles across, and this makes the
/// reader's password and grant the ones the service's settings name.
const ROLES: &str = "\\connect mash
\\getenv reader_password MASH_ANALYTICS_POSTGRES_PASSWORD
ALTER ROLE mash_analytics_reader PASSWORD :'reader_password';
GRANT mash_analytics_reader TO mash WITH INHERIT TRUE, SET FALSE;
";

/// Stand-ins for what a test cannot arrange otherwise; the service's own
/// start leaves them empty.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Hooks {
    /// The free space to report instead of the filesystem's.
    pub(super) available: Option<u64>,
    /// End the run with an error once this step's work is done, before the
    /// next step is recorded, as if the start were stopped there.
    pub(super) interrupt: Option<Step>,
}

/// One upgrade: the service's database, the build this release pins and
/// the credentials the service's settings hold.
pub(super) struct Job<'a> {
    pub(super) layout: &'a Layout,
    /// The pinned build's directory and its version, such as `19.0.0`.
    pub(super) program: PathBuf,
    pub(super) build: &'a str,
    pub(super) port: u16,
    pub(super) password: &'a str,
    pub(super) reader_password: &'a str,
    pub(super) hooks: Hooks,
}

fn tools<'t>(program: &'t Path, log: &'t Path) -> Tools<'t> {
    Tools {
        program,
        log,
        purpose: Purpose::Upgrade,
    }
}

impl Job<'_> {
    fn interrupted(&self, step: Step) -> Result<(), AppError> {
        if self.hooks.interrupt == Some(step) {
            return Err(AppError::internal(format!(
                "stopped after {step:?} for a test"
            )));
        }
        Ok(())
    }

    fn available(&self) -> Result<u64, AppError> {
        match self.hooks.available {
            Some(available) => Ok(available),
            None => crate::platform::available_space(&self.layout.root).map_err(AppError::io),
        }
    }

    /// Bring the database to this release's major version when an earlier
    /// one wrote it, or finish an upgrade a stopped start began. Returns
    /// the upgrade once its database is verified; [`Upgrade::finish`] ends
    /// it after the server answered. `progress` is told each step.
    pub(super) async fn run(
        &self,
        progress: &mut (dyn FnMut(&str) + Send),
    ) -> Result<Option<Upgrade>, AppError> {
        let mut upgrade = match Upgrade::read(self.layout)? {
            Some(upgrade) => upgrade,
            None => match database::found(&self.layout.postgres(), database::current_major()) {
                Found::Earlier { build, .. } => Upgrade {
                    from: build,
                    to: self.build.to_owned(),
                    began: record::now(),
                    step: Step::BackingUp,
                    before: None,
                    database_bytes: None,
                    backup_bytes: None,
                    process: None,
                },
                _ => return Ok(None),
            },
        };
        if upgrade.step <= Step::Linking {
            self.put_back(&mut upgrade).await?;
            self.link(&mut upgrade, progress).await?;
        }
        if upgrade.to != self.build {
            return Err(AppError::configuration(format!(
                "An upgrade of the history database to PostgreSQL {} was begun by another Mash release and not finished. Nothing was changed. Run `mash services start` with that release to finish it, then with this one.",
                upgrade.to
            )));
        }
        if upgrade.step <= Step::Switching {
            progress("moving the upgraded database into place");
            upgrade.reach(self.layout, Step::Switching)?;
            steps::switch(self.layout, &upgrade)?;
            upgrade.reach(self.layout, Step::Switched)?;
            self.interrupted(Step::Switched)?;
        }
        if upgrade.step == Step::Switched {
            progress("checking the upgraded database");
            self.verify(&upgrade).await?;
            upgrade.reach(self.layout, Step::Verified)?;
        }
        Ok(Some(upgrade))
    }

    /// Undo what a stopped start did before the point of no return, so the
    /// earlier database is as it was and can be read again.
    async fn put_back(&self, upgrade: &mut Upgrade) -> Result<(), AppError> {
        if let Some(pid) = upgrade
            .process
            .filter(|pid| crate::platform::daemon::alive(*pid))
        {
            return Err(AppError::conflict(format!(
                "An earlier `mash services start` left `pg_upgrade` (process {pid}) upgrading the history database. Wait for it to end, then run `mash services start` again. Nothing was changed."
            )));
        }
        steps::stop_leftover(&record::staging(self.layout)).await?;
        steps::stop_leftover(&self.layout.postgres()).await?;
        steps::put_back(self.layout)?;
        if upgrade.step == Step::BackingUp {
            let _ = std::fs::remove_file(upgrade.backup(self.layout));
        }
        // A new release may have pinned a newer build since.
        self.build.clone_into(&mut upgrade.to);
        upgrade.process = None;
        Ok(())
    }

    /// From an unchanged earlier database to an upgraded one beside it.
    async fn link(
        &self,
        upgrade: &mut Upgrade,
        progress: &mut (dyn FnMut(&str) + Send),
    ) -> Result<(), AppError> {
        let layout = self.layout;
        let earlier = steps::earlier_program(&layout.programs(), &upgrade.from)
            .ok_or_else(|| self.no_earlier_program(&upgrade.from))?;
        let log = layout.log(LOG);
        let (old, new) = (tools(&earlier, &log), tools(&self.program, &log));
        progress(&format!(
            "backing up the PostgreSQL {} database",
            upgrade.from
        ));
        let server = old.serve(&layout.postgres(), self.port).await?;
        let backed_up = self.back_up(&new, upgrade).await;
        let stopped = server.stop().await;
        backed_up?;
        stopped?;
        if upgrade.step == Step::BackingUp {
            let contents = upgrade.before.unwrap_or(record::Contents {
                schema: 0,
                chats: 0,
                messages: 0,
                records: 0,
            });
            if !steps::opens(&new, &upgrade.backup(layout), &contents).await? {
                return Err(new.failed("the backup it made first does not open"));
            }
            self.interrupted(Step::BackingUp)?;
            upgrade.reach(layout, Step::BackedUp)?;
        }
        progress(&format!("upgrading to PostgreSQL {}", upgrade.to));
        let staging = record::staging(layout);
        let checksums = steps::checksums(&old, &layout.postgres()).await?;
        database::initdb(&new, &layout.root, &staging, self.password, &checksums).await?;
        let work = record::work(layout);
        crate::platform::durable::directory(&work).map_err(AppError::io)?;
        let environment = [("PGPASSWORD", self.password)];
        let check = steps::pg_upgrade_arguments(layout, &earlier, &self.program, self.port, true);
        new.run_in("pg_upgrade", &check, &environment, steps::LONG, Some(&work))
            .await?;
        upgrade.reach(layout, Step::Linking)?;
        let arguments =
            steps::pg_upgrade_arguments(layout, &earlier, &self.program, self.port, false);
        let output = super::database::append(&log)?;
        let mut child = new
            .command("pg_upgrade")
            .args(&arguments)
            .envs(environment)
            .current_dir(&work)
            .stdout(output.try_clone().map_err(AppError::io)?)
            .stderr(output)
            .spawn()
            .map_err(|error| new.failed(&format!("`pg_upgrade` could not be run ({error})")))?;
        upgrade.process = child.id();
        upgrade.write(layout)?;
        match tokio::time::timeout(steps::LONG, child.wait()).await {
            Ok(Ok(status)) if status.success() => {}
            Ok(_) => return Err(new.failed("`pg_upgrade` failed")),
            Err(_) => return Err(new.failed("`pg_upgrade` did not finish")),
        }
        self.interrupted(Step::Linking)?;
        upgrade.process = None;
        upgrade.reach(layout, Step::Upgraded)
    }

    /// With the earlier database running: read what it holds, check the
    /// room, and back it up unless a backup of the same contents is there.
    async fn back_up(&self, new: &Tools<'_>, upgrade: &mut Upgrade) -> Result<(), AppError> {
        let (contents, bytes) = steps::measure(new, self.port, self.password).await?;
        let path = upgrade.backup(self.layout);
        let reuse = upgrade.step >= Step::BackedUp
            && upgrade.before == Some(contents)
            && steps::opens(new, &path, &contents).await?;
        steps::room(
            self.available()?,
            if reuse { 0 } else { bytes },
            &self.layout.root,
        )?;
        if reuse {
            return Ok(());
        }
        upgrade.before = Some(contents);
        upgrade.database_bytes = Some(bytes);
        upgrade.reach(self.layout, Step::BackingUp)?;
        crate::platform::durable::directory(&upgrade.directory(self.layout))
            .map_err(AppError::io)?;
        steps::back_up(new, self.port, self.password, &path).await?;
        upgrade.backup_bytes = Some(std::fs::metadata(&path).map_err(AppError::io)?.len());
        upgrade.write(self.layout)
    }

    /// Start the upgraded database, give the analytics reader the service's
    /// settings, and check it holds what the earlier one did.
    async fn verify(&self, upgrade: &Upgrade) -> Result<(), AppError> {
        let log = self.layout.log(LOG);
        let tools = tools(&self.program, &log);
        let server = tools.serve(&self.layout.postgres(), self.port).await?;
        let checked = async {
            let environment = [
                ("PGPASSWORD", self.password),
                ("MASH_ANALYTICS_POSTGRES_PASSWORD", self.reader_password),
            ];
            database::script(&tools, &self.layout.root, self.port, ROLES, &environment).await?;
            let (after, _) = steps::measure(&tools, self.port, self.password).await?;
            if Some(after) != upgrade.before {
                let held = upgrade.before.as_ref().map_or_else(String::new, Contents::describe);
                return Err(AppError::shared(format!(
                    "The upgraded history database holds {}, and the earlier one held {held}. The service was not started. Nothing was deleted: the earlier database is kept in {} and must not be started, and the backup made first is {}; restore it as https://getmash.io/upgrades/#restore-the-upgrades-backup describes.",
                    after.describe(),
                    upgrade.kept(self.layout).display(),
                    upgrade.backup(self.layout).display()
                )));
            }
            // `pg_upgrade` carries statistics across; this fills any gaps.
            let arguments: Vec<std::ffi::OsString> = [
                "--host=127.0.0.1".to_owned(),
                format!("--port={}", self.port),
                "--username=mash".to_owned(),
                "--all".to_owned(),
                "--analyze-in-stages".to_owned(),
                "--missing-stats-only".to_owned(),
            ]
            .map(Into::into)
            .to_vec();
            tools
                .run("vacuumdb", &arguments, &environment[..1], steps::LONG)
                .await
        }
        .await;
        let stopped = server.stop().await;
        checked?;
        stopped?;
        let _ = std::fs::remove_dir_all(record::work(self.layout));
        Ok(())
    }

    fn no_earlier_program(&self, build: &str) -> AppError {
        let directory = self.layout.postgres();
        let refusal = database::refusal(
            &directory,
            &Found::Other {
                build: build.to_owned(),
            },
        );
        AppError::configuration(format!(
            "Upgrading the history database in place needs the PostgreSQL {build} programs that created it, and {} holds none (`mash uninstall` removes them). {}",
            self.layout.programs().display(),
            refusal.error.message
        ))
    }
}

/// What to tell the person once an upgrade is done and the server answers.
pub(super) fn told(receipt: &Receipt) -> String {
    let mb = |bytes: u64| bytes.div_ceil(1_000_000);
    format!(
        "The history database was upgraded from PostgreSQL {} to {} and checked: {} chats and {} messages, as before.\n\
         A backup was made first: {} ({} MB). Keep it until you are satisfied; it restores into a new service with `pg_restore`.\n\
         The earlier database is kept in {}. It shares files with the upgraded one, so it must never be started again, and Mash refuses to. Removing it frees little space. Once you are satisfied, remove it with\n  rm -rf '{}'",
        receipt.from,
        receipt.to,
        receipt.contents.chats,
        receipt.contents.messages,
        receipt.backup.display(),
        mb(receipt.backup_bytes),
        receipt.kept.display(),
        receipt.kept.display()
    )
}

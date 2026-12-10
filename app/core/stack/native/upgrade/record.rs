//! What an upgrade of the history database writes down: how far it got, in
//! a small file the next `mash services start` reads to carry on or to put
//! the earlier database back, and, once it is done, a receipt kept beside
//! its backup.
use super::super::layout::Layout;
use crate::AppError;
use crate::platform::durable;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const LIMIT: usize = 64 * 1024;

/// How far an upgrade got. The steps are in order; everything up to
/// [`Step::Upgraded`] leaves the earlier database where it was and able to
/// start, and [`Step::Switching`] is the point of no return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::core::stack) enum Step {
    /// The backup is being written; a file at its place may be partial.
    BackingUp,
    /// The backup is written and opens; the earlier database is unchanged.
    BackedUp,
    /// `pg_upgrade --link` may have begun. The earlier database's files are
    /// shared with the new one's from here, but it may still be started
    /// again as long as the new one never was (`pg_upgrade`'s "Reverting to
    /// old cluster").
    Linking,
    /// `pg_upgrade` finished; the upgraded database waits beside the earlier.
    Upgraded,
    /// The upgraded database is being moved into the earlier one's place.
    /// From here anything may start it, so the earlier one is never started
    /// again: the upgrade only goes forward.
    Switching,
    /// The upgraded database is in place; the earlier one is kept aside.
    Switched,
    /// The upgraded database holds what the earlier one did.
    Verified,
}

/// What the history database holds, compared before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::core::stack) struct Contents {
    /// The newest migration applied, 0 before the server first ran.
    pub(in crate::core::stack) schema: i64,
    pub(in crate::core::stack) chats: i64,
    pub(in crate::core::stack) messages: i64,
    pub(in crate::core::stack) records: i64,
}

impl Contents {
    /// As a person reads it: `2 chats, 5 messages and 0 saved memories at
    /// schema 26`.
    pub(super) fn describe(&self) -> String {
        format!(
            "{} chats, {} messages and {} saved memories at schema {}",
            self.chats, self.messages, self.records, self.schema
        )
    }
}

/// An upgrade under way, as `upgrade.json` beside the service's state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::core::stack) struct Upgrade {
    /// The build that created the earlier database, such as `19.0.0`.
    pub(in crate::core::stack) from: String,
    /// The build it is upgraded to.
    pub(in crate::core::stack) to: String,
    /// When it began, in UTC, as `20261210T120000Z`: it names the backup's
    /// directory and the kept database.
    pub(in crate::core::stack) began: String,
    pub(in crate::core::stack) step: Step,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::core::stack) before: Option<Contents>,
    /// `pg_database_size` of the earlier database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::core::stack) database_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::core::stack) backup_bytes: Option<u64>,
    /// The `pg_upgrade` process while it links.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::core::stack) process: Option<u32>,
}

/// What a finished upgrade did, kept as `receipt.json` beside its backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::core::stack) struct Receipt {
    pub(in crate::core::stack) from: String,
    pub(in crate::core::stack) to: String,
    pub(in crate::core::stack) began: String,
    pub(in crate::core::stack) finished: String,
    pub(in crate::core::stack) backup: PathBuf,
    pub(in crate::core::stack) backup_bytes: u64,
    /// The earlier data directory, which must never be started again.
    pub(in crate::core::stack) kept: PathBuf,
    pub(in crate::core::stack) contents: Contents,
    /// The Mash server answered on the upgraded database.
    pub(in crate::core::stack) server_answered: bool,
}

/// Now in UTC, as [`Upgrade::began`] writes it.
pub(super) fn now() -> String {
    jiff::Timestamp::now()
        .strftime("%Y%m%dT%H%M%SZ")
        .to_string()
}

pub(super) fn state_file(layout: &Layout) -> PathBuf {
    layout.root.join("upgrade.json")
}

/// Where `pg_upgrade --link` builds the upgraded database.
pub(super) fn staging(layout: &Layout) -> PathBuf {
    layout.data().join("postgres.upgrade")
}

/// `pg_upgrade`'s working directory and the place of its socket.
pub(super) fn work(layout: &Layout) -> PathBuf {
    layout.root.join("upgrade")
}

impl Upgrade {
    /// The upgrade under way, if one is. A file that cannot be read is an
    /// error: guessing could start the wrong database.
    pub(super) fn read(layout: &Layout) -> Result<Option<Self>, AppError> {
        let path = state_file(layout);
        let bytes = match durable::read(&path, LIMIT) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(AppError::io(error)),
        };
        serde_json::from_slice(&bytes).map(Some).map_err(|_| {
            AppError::configuration(format!(
                "{} records an upgrade of the history database and cannot be read. Nothing was changed. Restore it, or see https://getmash.io/upgrades/#postgresql-major-upgrades",
                path.display()
            ))
        })
    }

    /// Replace the file durably, so the next start reads this step.
    pub(super) fn write(&self, layout: &Layout) -> Result<(), AppError> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|_| AppError::internal("could not encode the upgrade's state"))?;
        durable::replace(&state_file(layout), &bytes).map_err(AppError::io)
    }

    /// Record `step` durably.
    pub(super) fn reach(&mut self, layout: &Layout, step: Step) -> Result<(), AppError> {
        self.step = step;
        self.write(layout)
    }

    /// The directory of its backup and receipt.
    pub(super) fn directory(&self, layout: &Layout) -> PathBuf {
        layout.root.join("upgrades").join(&self.began)
    }

    pub(super) fn backup(&self, layout: &Layout) -> PathBuf {
        self.directory(layout).join("history.dump")
    }

    /// Where the earlier data directory is kept once the upgraded one
    /// takes its place.
    pub(super) fn kept(&self, layout: &Layout) -> PathBuf {
        let major = self.from.split('.').next().unwrap_or_default();
        layout
            .data()
            .join(format!("postgres.old-{major}-{}", self.began))
    }

    /// Write the receipt and end the upgrade.
    pub(in crate::core::stack) fn finish(
        &self,
        layout: &Layout,
        answered: bool,
    ) -> Result<Receipt, AppError> {
        let receipt = Receipt {
            from: self.from.clone(),
            to: self.to.clone(),
            began: self.began.clone(),
            finished: now(),
            backup: self.backup(layout),
            backup_bytes: self.backup_bytes.unwrap_or_default(),
            kept: self.kept(layout),
            contents: self
                .before
                .ok_or_else(|| AppError::internal("a verified upgrade records its contents"))?,
            server_answered: answered,
        };
        let bytes = serde_json::to_vec_pretty(&receipt)
            .map_err(|_| AppError::internal("could not encode the upgrade's receipt"))?;
        durable::replace(&self.directory(layout).join("receipt.json"), &bytes)
            .map_err(AppError::io)?;
        durable::remove_file(&state_file(layout)).map_err(AppError::io)?;
        Ok(receipt)
    }
}

/// Whether an upgrade is under way here.
pub(in crate::core::stack) fn pending(layout: &Layout) -> bool {
    state_file(layout).exists()
}

/// The text a kept data directory holds, saying what it is.
pub(super) fn kept_note(upgrade: &Upgrade, upgraded: &Path) -> String {
    format!(
        "This is the PostgreSQL {} history database that `mash services start` upgraded to PostgreSQL {} with `pg_upgrade --link` ({}). Its files are shared with {}, so it must never be started again, and Mash refuses to. Remove this directory once you are satisfied with the upgrade.\n",
        upgrade.from,
        upgrade.to,
        upgrade.began,
        upgraded.display()
    )
}

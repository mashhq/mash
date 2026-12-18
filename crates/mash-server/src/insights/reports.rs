//! Revision-checked saved chart definitions, separate from reflection caches.
use super::analysis::topics::{self, Work};
use mash_model::platform;
use mash_protocol::insights::reports::{Action, Definition, Saved};
use std::path::{Path, PathBuf};

mod bounds;
pub(super) mod documents;
mod files;
pub(super) mod questions;
pub(in crate::insights) mod runtime;
pub(in crate::insights) mod service;
mod shape;
#[cfg(test)]
mod tests;

const MAX_BYTES: usize = 20 * 1024 * 1024;
const MAX_REPORTS: usize = 1000;

#[derive(Debug)]
pub(super) enum Error {
    Work(topics::Error),
    Io(std::io::Error),
    InvalidId,
    InvalidReport(&'static str),
    InvalidDefinition(&'static str),
    Limit(&'static str),
    Revision,
    Conflict,
    NotFound,
    LockTimeout,
}
pub(super) type Result<T> = std::result::Result<T, Error>;

impl From<topics::Error> for Error {
    fn from(error: topics::Error) -> Self {
        Self::Work(error)
    }
}
impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

pub(super) struct Store {
    directory: PathBuf,
}

impl Store {
    pub(super) fn open(directory: &Path, work: &Work<'_>) -> Result<Self> {
        work.allocation(
            directory
                .as_os_str()
                .len()
                .saturating_mul(2)
                .saturating_add(4096),
        )?;
        if std::fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err(Error::InvalidReport(
                "A saved report directory cannot be a symbolic link.",
            ));
        }
        platform::durable::directory(directory)?;
        Ok(Self {
            directory: directory.to_path_buf(),
        })
    }

    pub(super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        work.check()?;
        Ok(size_of::<Self>().saturating_add(self.directory.capacity()))
    }

    fn remaining<'a>(&self, work: &Work<'a>, held: usize) -> Result<Work<'a>> {
        work.check()?;
        Ok(Work {
            deadline: work.deadline,
            cancelled: work.cancelled,
            max_bytes: work
                .max_bytes
                .checked_sub(
                    self.retained_bytes(work)?
                        .saturating_add(held)
                        .saturating_add(self.directory.capacity().saturating_mul(3))
                        .saturating_add(4096),
                )
                .ok_or(topics::Error::Budget)?,
        })
    }

    pub(super) fn list(&self, work: &Work<'_>) -> Result<Vec<Saved>> {
        let child = self.remaining(work, 0)?;
        let _lock = files::lock(&self.directory, &child)?;
        let paths = files::paths(&self.directory, &child)?;
        let mut held = paths.iter().fold(
            paths.capacity().saturating_mul(size_of::<PathBuf>()),
            |bytes, path| bytes.saturating_add(path.capacity()),
        );
        let mut rows = Vec::new();
        for path in &paths {
            child.check()?;
            let id = path
                .file_stem()
                .and_then(|name| name.to_str())
                .ok_or(Error::InvalidId)?;
            let next = Work {
                max_bytes: child
                    .max_bytes
                    .checked_sub(held)
                    .ok_or(topics::Error::Budget)?,
                ..child
            };
            let saved = self.read(id, &next)?;
            child.allocation(
                held.saturating_add(bounds::saved(&saved, &child)?)
                    .saturating_add(saved.definition.name.len().saturating_mul(12))
                    .saturating_add(size_of::<(String, Saved)>()),
            )?;
            let key = super::analysis::topics::unicode::casefold(&saved.definition.name, &child)?;
            held = held
                .saturating_add(bounds::saved(&saved, &child)?)
                .saturating_add(key.capacity())
                .saturating_add(size_of::<(String, Saved)>());
            child.allocation(held)?;
            rows.try_reserve_exact(1)
                .map_err(|_| topics::Error::Budget)?;
            rows.push((key, saved));
        }
        // A valid record's ID is its filename. This explicit second key
        // preserves Python's stable filename ties without sorting scratch.
        rows.sort_unstable_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.id.cmp(&right.1.id))
        });
        child.allocation(held.saturating_add(rows.len().saturating_mul(size_of::<Saved>())))?;
        Ok(rows.into_iter().map(|(_, saved)| saved).collect())
    }

    pub(super) fn get(&self, id: &str, work: &Work<'_>) -> Result<Saved> {
        let child = self.remaining(work, 0)?;
        let _lock = files::lock(&self.directory, &child)?;
        self.read(id, &child)
    }

    pub(super) fn save(
        &self,
        definition: &Definition,
        id: Option<&str>,
        revision: Option<u64>,
        work: &Work<'_>,
    ) -> Result<Saved> {
        if id.is_some() != revision.is_some() {
            return Err(Error::Revision);
        }
        let held = definition_bytes(definition, work)?;
        let child = self.remaining(work, held)?;
        shape::definition(definition, &child)?;
        let _lock = files::lock(&self.directory, &child)?;
        self.save_locked(definition, id, revision, &child)
    }

    fn save_locked(
        &self,
        definition: &Definition,
        id: Option<&str>,
        revision: Option<u64>,
        work: &Work<'_>,
    ) -> Result<Saved> {
        let now = jiff::Timestamp::now().to_string();
        let definition_bytes = bounds::definition(definition, work)?;
        let mut report = if let Some(id) = id {
            let mut saved = self.read(id, work)?;
            check_revision(&saved, revision)?;
            work.allocation(bounds::saved(&saved, work)?.saturating_add(definition_bytes))?;
            saved.definition = definition.clone();
            saved
        } else {
            if files::count(&self.directory, work)? >= MAX_REPORTS {
                return Err(Error::Limit("Delete a report before saving another."));
            }
            work.allocation(definition_bytes.saturating_add(4096))?;
            Saved {
                format_version: 2,
                id: files::identifier()?,
                revision: 0,
                created_at: now.clone(),
                updated_at: now.clone(),
                definition: definition.clone(),
                result: None,
                needs_refresh: true,
            }
        };
        report.revision = report.revision.checked_add(1).ok_or(Error::Limit(
            "The report revision exceeds the supported range.",
        ))?;
        report.updated_at = now;
        report.result = None;
        report.needs_refresh = true;
        self.write(&report, work)?;
        Ok(report)
    }

    pub(super) fn delete(&self, id: &str, revision: u64, work: &Work<'_>) -> Result<()> {
        let child = self.remaining(work, 0)?;
        let _lock = files::lock(&self.directory, &child)?;
        check_revision(&self.read(id, &child)?, Some(revision))?;
        child.check()?;
        platform::durable::remove_file(&files::path(&self.directory, id)?)?;
        Ok(())
    }

    /// Final revision check after external query work, under the same lock as
    /// edits. The caller retains/admitted its owned result across this call,
    /// attaches it immediately to this returned envelope and admits encoding.
    /// No result is copied or persisted here. A later edit may occur after the
    /// check, exactly as with the released Python `complete_refresh` operation.
    pub(super) fn refreshed_definition(
        &self,
        id: &str,
        revision: u64,
        work: &Work<'_>,
    ) -> Result<Saved> {
        let child = self.remaining(work, 0)?;
        let _lock = files::lock(&self.directory, &child)?;
        let mut saved = self.read(id, &child)?;
        check_revision(&saved, Some(revision))?;
        saved.needs_refresh = false;
        Ok(saved)
    }

    pub(super) fn duplicate(
        &self,
        id: &str,
        revision: u64,
        name: &str,
        work: &Work<'_>,
    ) -> Result<Saved> {
        let child = self.remaining(work, name.len())?;
        let _lock = files::lock(&self.directory, &child)?;
        let mut saved = self.read(id, &child)?;
        check_revision(&saved, Some(revision))?;
        shape::name(name)?;
        let held = bounds::saved(&saved, &child)?.saturating_add(name.len());
        child.allocation(held)?;
        name.clone_into(&mut saved.definition.name);
        let next = Work {
            max_bytes: child
                .max_bytes
                .checked_sub(held)
                .ok_or(topics::Error::Budget)?,
            ..child
        };
        self.save_locked(&saved.definition, None, None, &next)
    }
}

fn check_revision(saved: &Saved, revision: Option<u64>) -> Result<()> {
    if Some(saved.revision) == revision {
        Ok(())
    } else {
        Err(Error::Conflict)
    }
}

/// Concrete borrowed definition admission for the future authenticated caller.
pub(super) fn definition_bytes(value: &Definition, work: &Work<'_>) -> Result<usize> {
    bounds::definition(value, work)
}

/// Request shape is separate from the store's revision/error precedence.
pub(super) fn validate(action: &Action, work: &Work<'_>) -> Result<()> {
    work.check()?;
    let (id, revision) = match action {
        Action::List => return Ok(()),
        Action::Get { id } => (id, None),
        Action::Save {
            definition,
            id,
            expected_revision,
        } => {
            if id.is_some() != expected_revision.is_some() {
                return Err(Error::Revision);
            }
            definition_bytes(definition, work)?;
            shape::definition(definition, work)?;
            let Some(id) = id else { return Ok(()) };
            (id, *expected_revision)
        }
        Action::Delete {
            id,
            expected_revision,
        }
        | Action::Refresh {
            id,
            expected_revision,
        } => (id, Some(*expected_revision)),
        Action::Duplicate {
            id,
            expected_revision,
            name,
        } => {
            if !(1..=160).contains(&name.chars().take(161).count()) {
                return Err(Error::InvalidDefinition(
                    "Duplicate names require 1 to 160 characters.",
                ));
            }
            (id, Some(*expected_revision))
        }
    };
    files::path(Path::new(""), id)?;
    if revision == Some(0) {
        return Err(Error::Revision);
    }
    Ok(())
}

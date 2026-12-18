//! Private reflection files: compatible paid scores, writeups and disposable facts.
mod codec;
mod files;
mod forget;
mod key;
mod objects;
mod retained;
mod saved;
mod score_bytes;
mod shape;
#[cfg(test)]
mod tests;

use super::{Work, period::Resolved};
use crate::insights::analysis::topics;
pub(super) use codec::{Mode, decode_writeup};
pub(super) use codec::{area, automation};
pub(super) use files::{lock, read};
pub(super) use forget::forget;
pub(super) use key::Scope;
pub(super) use objects::records;
pub(super) use saved::admit;
pub(super) use saved::encode;
pub(super) use saved::{RecordRef, SavedFacts, SavedReflection, SavedScores, StaleWriteup};
pub(super) use shape::{pushback_shape, writeup_shape};
use std::{
    io,
    path::{Path, PathBuf},
};

const WRITEUP_BYTES: usize = 2 * 1024 * 1024;
const FACTS_BYTES: usize = 4 * 1024 * 1024;
const SCORES_BYTES: usize = 4 * 1024 * 1024;
const ENTRIES: usize = 1000;
const FACTS_SUFFIX: &str = ".facts.json";
const SCORES_SUFFIX: &str = ".scores.json";

#[derive(Debug)]
pub(super) enum Error {
    Work(topics::Error),
    Io(io::Error),
    InvalidReflection(&'static str),
    ReflectionLimit(&'static str),
    InvalidScope,
    LockTimeout,
}
pub(super) type Result<T> = std::result::Result<T, Error>;
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<topics::Error> for Error {
    fn from(error: topics::Error) -> Self {
        Self::Work(error)
    }
}
impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        saved::period_error(error)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Work(error) => write!(formatter, "reflection store work stopped: {error:?}"),
            Self::Io(error) => write!(formatter, "reflection store filesystem error: {error}"),
            Self::InvalidReflection(message) | Self::ReflectionLimit(message) => {
                formatter.write_str(message)
            }
            Self::InvalidScope => formatter.write_str("Invalid reflection report scope."),
            Self::LockTimeout => formatter.write_str("Reflection storage is busy."),
        }
    }
}

pub(super) struct KeptScores {
    pub pushback: mash_protocol::insights::reflection::Pushback,
    pub digest: String,
}

pub(super) struct Store {
    directory: PathBuf,
    scope: Option<Scope>,
}

impl Store {
    /// The caller supplies its authenticated group's reports directory.
    /// Call on the admitted blocking worker; this module never resolves groups.
    pub(super) fn open(reports: &Path, mut scope: Option<Scope>, work: &Work<'_>) -> Result<Self> {
        if let Some(scope) = &mut scope {
            scope.canonical(work)?;
        }
        work.check()?;
        let directory = reports.join("reflections");
        mash_model::platform::durable::directory(&directory)?;
        Ok(Self { directory, scope })
    }

    fn path(
        &self,
        nodes: Option<&[String]>,
        period: &Resolved,
        suffix: &str,
        work: &Work<'_>,
    ) -> Result<PathBuf> {
        Ok(self.directory.join(format!(
            "{}{suffix}",
            key::key(nodes, period, self.scope.as_ref(), work)?
        )))
    }

    pub(super) fn get(
        &self,
        nodes: Option<&[String]>,
        period: &Resolved,
        work: &Work<'_>,
    ) -> Result<Option<SavedReflection>> {
        let lock = self.writeup_lock(work)?;
        self.get_locked(nodes, period, &lock, work)
    }

    /// The caller retains this old-writeup lock across section adoption.
    pub(super) fn writeup_lock(&self, work: &Work<'_>) -> Result<mash_model::file_lock::FileLock> {
        files::lock(&self.directory, work)
    }

    pub(super) fn get_locked(
        &self,
        nodes: Option<&[String]>,
        period: &Resolved,
        _lock: &mash_model::file_lock::FileLock,
        work: &Work<'_>,
    ) -> Result<Option<SavedReflection>> {
        let path = self.path(nodes, period, ".json", work)?;
        let Some(raw) = files::read(&path, WRITEUP_BYTES, work)? else {
            return Ok(None);
        };
        if saved::older(&raw) {
            return Ok(None);
        }
        let saved = saved::reflection(&raw, work)?;
        saved.validate(work)?;
        saved::identity(saved.nodes.as_deref(), &saved.period, nodes, period, work)?;
        Ok(Some(saved))
    }

    /// An unusable facts copy costs a fresh read, never the loss of paid scores.
    pub(super) fn facts(
        &self,
        nodes: Option<&[String]>,
        period: &Resolved,
        work: &Work<'_>,
    ) -> Result<Option<SavedFacts>> {
        let path = self.path(nodes, period, FACTS_SUFFIX, work)?;
        let _lock = files::lock(&self.directory, work)?;
        let raw = match files::read(&path, FACTS_BYTES, work) {
            Ok(Some(raw)) => raw,
            Ok(None) | Err(Error::InvalidReflection(_)) => return Ok(None),
            Err(error) => return Err(error),
        };
        let saved = match saved::facts(&raw, work) {
            Ok(saved) => saved,
            Err(Error::Work(error)) => return Err(Error::Work(error)),
            Err(_) => return Ok(None),
        };
        match saved.validate(work) {
            Ok(()) => {}
            Err(Error::Work(error)) => return Err(Error::Work(error)),
            Err(_) => return Ok(None),
        }
        match saved::identity(saved.nodes.as_deref(), &saved.period, nodes, period, work) {
            Ok(()) => Ok(Some(saved)),
            Err(Error::InvalidReflection(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(super) fn scores_digest(
        &self,
        nodes: Option<&[String]>,
        period: &Resolved,
        work: &Work<'_>,
    ) -> Result<Option<String>> {
        let path = self.path(nodes, period, SCORES_SUFFIX, work)?;
        let _lock = files::lock(&self.directory, work)?;
        Ok(files::read(&path, SCORES_BYTES, work)?.map(|raw| saved::digest(&raw)))
    }

    pub(super) fn scores(
        &self,
        nodes: Option<&[String]>,
        period: &Resolved,
        work: &Work<'_>,
    ) -> Result<Option<KeptScores>> {
        let path = self.path(nodes, period, SCORES_SUFFIX, work)?;
        let _lock = files::lock(&self.directory, work)?;
        let Some(raw) = files::read(&path, SCORES_BYTES, work)? else {
            return Ok(None);
        };
        saved::admit(&raw, work)?;
        let saved: SavedScores = saved::decode(&raw)?;
        saved.validate(work)?;
        saved::identity(saved.nodes.as_deref(), &saved.period, nodes, period, work)?;
        Ok(Some(KeptScores {
            pushback: saved.pushback,
            digest: saved::digest(&raw),
        }))
    }

    pub(super) fn save(&self, saved: &SavedReflection, work: &Work<'_>) -> Result<()> {
        saved.validate(work)?;
        let raw = saved::encode(saved, WRITEUP_BYTES, work)?;
        self.write(saved.nodes.as_deref(), &saved.period, ".json", &raw, work)?;
        Ok(())
    }

    pub(super) fn save_facts(&self, saved: &SavedFacts, work: &Work<'_>) -> Result<()> {
        saved.validate(work)?;
        let raw = match saved::encode(saved, FACTS_BYTES, work) {
            Ok(raw) => raw,
            Err(Error::ReflectionLimit(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        match self.write(
            saved.nodes.as_deref(),
            &saved.period,
            FACTS_SUFFIX,
            &raw,
            work,
        ) {
            Err(Error::ReflectionLimit(_)) => Ok(()),
            other => other,
        }
    }

    pub(super) fn save_scores(&self, saved: &SavedScores, work: &Work<'_>) -> Result<String> {
        saved.validate(work)?;
        let raw = saved::encode(saved, SCORES_BYTES, work)?;
        self.write(
            saved.nodes.as_deref(),
            &saved.period,
            SCORES_SUFFIX,
            &raw,
            work,
        )?;
        Ok(saved::digest(&raw))
    }

    fn write(
        &self,
        nodes: Option<&[String]>,
        period: &mash_protocol::insights::reflection::Period,
        suffix: &str,
        raw: &[u8],
        work: &Work<'_>,
    ) -> Result<()> {
        let period = super::period::resolve(period, work).map_err(saved::period_error)?;
        let path = self.path(nodes, &period, suffix, work)?;
        let _lock = files::lock(&self.directory, work)?;
        if !path.exists() && files::count(&self.directory, suffix, work)? >= ENTRIES {
            return Err(Error::ReflectionLimit("Too many saved reflection files."));
        }
        work.check()?;
        mash_model::platform::durable::replace(&path, raw)?;
        work.check()?;
        Ok(())
    }

    /// Deliberately retain scores: deleting prose must not discard paid work.
    pub(super) fn delete(
        &self,
        nodes: Option<&[String]>,
        period: &Resolved,
        work: &Work<'_>,
    ) -> Result<()> {
        let lock = self.writeup_lock(work)?;
        self.retire_locked(nodes, period, &lock, work)
    }

    /// Retire prose and disposable facts only after every section was kept.
    pub(super) fn retire_locked(
        &self,
        nodes: Option<&[String]>,
        period: &Resolved,
        _lock: &mash_model::file_lock::FileLock,
        work: &Work<'_>,
    ) -> Result<()> {
        let writeup = self.path(nodes, period, ".json", work)?;
        let facts = self.path(nodes, period, FACTS_SUFFIX, work)?;
        mash_model::platform::durable::remove_file(&writeup)?;
        mash_model::platform::durable::remove_file(&facts)?;
        Ok(())
    }
}

//! Bounded section files use the existing private lock and durable writes.
use super::{MAX_BYTES, StorageError as Error, StorageResult as Result, Store, Work, codec, store};
#[cfg(test)]
use super::{MAX_SECTIONS, bounds};
#[cfg(test)]
use crate::insights::reflection;
#[cfg(test)]
use mash_model::platform;
#[cfg(test)]
use mash_protocol::insights::document_sections::ReportSectionKind as Kind;
use mash_protocol::insights::document_sections::Saved;
#[cfg(test)]
use sha2::{Digest, Sha256};
use std::path::Path;
#[cfg(test)]
use std::{fs, path::PathBuf};

impl Store {
    /// The caller has already derived the authenticated group's reports root.
    #[cfg(test)]
    pub(in super::super) fn open(reports: &Path, work: &Work<'_>) -> Result<Self> {
        work.check()?;
        let directory = reports.join("sections");
        platform::durable::directory(&directory)?;
        Ok(Self { directory })
    }

    #[cfg(test)]
    pub(super) fn path(&self, scope_key: &str, kind: Kind, work: &Work<'_>) -> Result<PathBuf> {
        if scope_key.len() != 64
            || !scope_key
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(Error::Invalid("The section scope is invalid."));
        }
        let mut digest = Sha256::new();
        reflection::hash_json(&mut digest, &(scope_key, kind), work)?;
        Ok(self
            .directory
            .join(format!("{}.json", reflection::hex(&digest.finalize()))))
    }

    pub(super) fn read(&self, path: &Path, work: &Work<'_>) -> Result<Option<Saved>> {
        if path.parent() != Some(self.directory.as_path()) {
            return Err(Error::Invalid("The section path is invalid."));
        }
        store::read(path, MAX_BYTES, work)?
            .map(|raw| codec::decode(&raw, work))
            .transpose()
    }

    /// Caller holds the section lock. Atomic replacement also syncs the directory.
    #[cfg(test)]
    pub(super) fn write(&self, path: &Path, mut saved: Saved, work: &Work<'_>) -> Result<Saved> {
        let retained = bounds::saved(&mut saved, work)?
            .saturating_add(self.directory.capacity())
            .saturating_add(path.as_os_str().len().saturating_mul(2));
        let bounded = Work {
            deadline: work.deadline,
            cancelled: work.cancelled,
            max_bytes: work
                .max_bytes
                .checked_sub(retained)
                .ok_or(reflection::topics::Error::Budget)?,
        };
        let work = &bounded;
        let raw = store::encode(&saved, MAX_BYTES, work)?;
        if !path.try_exists()? && self.count(work)? >= MAX_SECTIONS {
            return Err(Error::Limit("Too many written sections are kept."));
        }
        work.check()?;
        platform::durable::replace(path, &raw)?;
        work.check()?;
        Ok(saved)
    }

    #[cfg(test)]
    fn count(&self, work: &Work<'_>) -> Result<usize> {
        let mut count = 0;
        for entry in fs::read_dir(&self.directory)? {
            work.check()?;
            if entry?.file_name().to_str().is_some_and(json) {
                count += 1;
            }
            if count >= MAX_SECTIONS {
                break;
            }
        }
        Ok(count)
    }
}

/// Match the released case-sensitive *.json glob, including `.json` itself.
pub(super) fn json(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension == "json")
}

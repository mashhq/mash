//! Definition-only revision operations under the released per-directory lock.
use super::super::{Error as StoreError, files};
use super::{
    Definition, Result, SavedDocument, Work, bounds, require_question_periods, shape, topics,
};
use mash_model::platform;
use std::path::{Path, PathBuf};

pub(in crate::insights) struct Store {
    pub(super) directory: PathBuf,
}
impl Store {
    pub(in crate::insights) fn open(root: &Path, work: &Work<'_>) -> Result<Self> {
        work.allocation(
            root.as_os_str()
                .len()
                .saturating_mul(2)
                .saturating_add(4096),
        )?;
        let directory = root.join("documents");
        if std::fs::symlink_metadata(root).is_ok_and(|metadata| metadata.is_symlink())
            || std::fs::symlink_metadata(&directory).is_ok_and(|metadata| metadata.is_symlink())
        {
            return Err(
                StoreError::InvalidReport("A report directory cannot be a symbolic link.").into(),
            );
        }
        platform::durable::directory(&directory)?;
        Ok(Self { directory })
    }
    pub(in crate::insights) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let bytes = size_of::<Self>().saturating_add(self.directory.capacity());
        work.allocation(bytes)?;
        Ok(bytes)
    }
    fn remaining<'a>(&self, work: &Work<'a>, held: usize) -> Result<Work<'a>> {
        work.check()?;
        Ok(Work {
            max_bytes: work
                .max_bytes
                .checked_sub(
                    self.retained_bytes(work)?
                        .saturating_add(held)
                        .saturating_add(self.directory.capacity().saturating_mul(3))
                        .saturating_add(4096),
                )
                .ok_or(topics::Error::Budget)?,
            ..*work
        })
    }
    pub(in crate::insights) fn get(
        &self,
        id: &str,
        revision: Option<u64>,
        work: &Work<'_>,
    ) -> Result<SavedDocument> {
        let child = self.remaining(work, 0)?;
        let _lock = files::lock(&self.directory, &child)?;
        let value = self.read(id, &child)?;
        if let Some(revision) = revision {
            check_revision(&value, revision)?;
        }
        Ok(value)
    }
    pub(in crate::insights) fn list(&self, work: &Work<'_>) -> Result<Vec<SavedDocument>> {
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
            let next = Work {
                max_bytes: child
                    .max_bytes
                    .checked_sub(held)
                    .ok_or(topics::Error::Budget)?,
                ..child
            };
            let id = path
                .file_stem()
                .and_then(|value| value.to_str())
                .ok_or(StoreError::InvalidId)?;
            let saved = self.read(id, &next)?;
            child.allocation(
                held.saturating_add(bounds::saved(&saved, &child)?)
                    .saturating_add(saved.definition.name.len().saturating_mul(12))
                    .saturating_add(size_of::<(String, SavedDocument)>()),
            )?;
            let key = crate::insights::analysis::topics::unicode::casefold(
                &saved.definition.name,
                &child,
            )?;
            held = held
                .saturating_add(bounds::saved(&saved, &child)?)
                .saturating_add(key.capacity())
                .saturating_add(size_of::<(String, SavedDocument)>());
            child.allocation(held)?;
            rows.try_reserve_exact(1)
                .map_err(|_| topics::Error::Budget)?;
            rows.push((key, saved));
        }
        rows.sort_unstable_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.id.cmp(&right.1.id))
        });
        child.allocation(
            held.saturating_add(rows.len().saturating_mul(size_of::<SavedDocument>())),
        )?;
        Ok(rows.into_iter().map(|(_, saved)| saved).collect())
    }
    pub(in crate::insights) fn save(
        &self,
        definition: &Definition,
        id: Option<&str>,
        revision: Option<u64>,
        question_periods: bool,
        work: &Work<'_>,
    ) -> Result<SavedDocument> {
        if id.is_some() != revision.is_some() {
            return Err(StoreError::Revision.into());
        }
        let held = bounds::definition(definition, work)?;
        let child = self.remaining(work, held)?;
        shape::definition(definition, &child)?;
        let _lock = files::lock(&self.directory, &child)?;
        self.save_locked(definition, id, revision, question_periods, &child)
    }
    fn save_locked(
        &self,
        definition: &Definition,
        id: Option<&str>,
        revision: Option<u64>,
        question_periods: bool,
        work: &Work<'_>,
    ) -> Result<SavedDocument> {
        require_question_periods(definition, question_periods)?;
        let previous = if let Some(id) = id {
            let saved = self.read(id, work)?;
            check_revision(&saved, revision.ok_or(StoreError::Revision)?)?;
            require_question_periods(&saved.definition, question_periods)?;
            Some(saved)
        } else {
            if files::count(&self.directory, work)? >= super::super::MAX_REPORTS {
                return Err(StoreError::Limit("Delete a report before saving another.").into());
            }
            None
        };
        let old = previous
            .as_ref()
            .map(|value| bounds::saved(value, work))
            .transpose()?
            .unwrap_or(0);
        work.allocation(
            old.saturating_add(bounds::definition(definition, work)?)
                .saturating_add(4096),
        )?;
        let now = jiff::Timestamp::now().to_string();
        let mut saved = SavedDocument {
            format_version: 1,
            id: if let Some(value) = &previous {
                value.id.clone()
            } else {
                files::identifier()?
            },
            revision: previous
                .as_ref()
                .map_or(Some(1), |value| value.revision.checked_add(1))
                .ok_or(StoreError::Limit("The report revision is exhausted."))?,
            created_at: previous
                .as_ref()
                .map_or_else(|| now.clone(), |value| value.created_at.clone()),
            updated_at: now,
            definition: definition.clone(),
        };
        shape::canonical_scope(&mut saved.definition.scope, work)?;
        let next = Work {
            max_bytes: work
                .max_bytes
                .checked_sub(old)
                .ok_or(topics::Error::Budget)?,
            ..*work
        };
        self.write(&saved, &next)?;
        Ok(saved)
    }
    pub(in crate::insights) fn delete(
        &self,
        id: &str,
        revision: u64,
        work: &Work<'_>,
    ) -> Result<()> {
        let child = self.remaining(work, 0)?;
        let _lock = files::lock(&self.directory, &child)?;
        check_revision(&self.read(id, &child)?, revision)?;
        child.check()?;
        platform::durable::remove_file(&files::path(&self.directory, id)?)?;
        Ok(())
    }
    pub(in crate::insights) fn duplicate(
        &self,
        id: &str,
        revision: u64,
        name: &str,
        work: &Work<'_>,
    ) -> Result<SavedDocument> {
        let child = self.remaining(work, name.len())?;
        let _lock = files::lock(&self.directory, &child)?;
        let mut value = self.read(id, &child)?;
        check_revision(&value, revision)?;
        super::super::shape::name(name)?;
        child.allocation(bounds::saved(&value, &child)?.saturating_add(name.len()))?;
        value.definition.name = name.into();
        let held = bounds::saved(&value, &child)?;
        let next = Work {
            max_bytes: child
                .max_bytes
                .checked_sub(held)
                .ok_or(topics::Error::Budget)?,
            ..child
        };
        self.save_locked(&value.definition, None, None, true, &next)
    }
}
fn check_revision(value: &SavedDocument, revision: u64) -> Result<()> {
    if value.revision == revision {
        Ok(())
    } else {
        Err(StoreError::Conflict.into())
    }
}

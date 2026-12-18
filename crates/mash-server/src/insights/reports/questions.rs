//! Saved wording, independent of retired question planners and fitted results.
use super::{Error, Result, Work, files, topics};
use mash_model::platform;
use mash_protocol::insights::questions::{Action, SavedQuestion};
use std::path::{Path, PathBuf};

mod codec;
mod disk;
pub(in crate::insights) use codec::{decode, decode_action};
#[cfg(test)]
mod tests;
mod wording;

const MAX_BYTES: usize = 512 * 1024;
const MAX_QUESTIONS: usize = 500;
// Retained directory iteration and bounded filesystem/lock bookkeeping.
const IO_SCRATCH: usize = 64 * 1024;

pub(in crate::insights) struct Store {
    directory: PathBuf,
}

impl Store {
    /// The caller supplies the authenticated group's report root.
    pub(in crate::insights) fn open(root: &Path, work: &Work<'_>) -> Result<Self> {
        work.allocation(
            root.as_os_str()
                .len()
                .saturating_mul(2)
                .saturating_add(IO_SCRATCH),
        )?;
        let directory = root.join("questions");
        if std::fs::symlink_metadata(&directory).is_ok_and(|value| value.is_symlink()) {
            return Err(Error::InvalidReport(
                "A saved question directory cannot be a link.",
            ));
        }
        platform::durable::directory(&directory)?;
        Ok(Self { directory })
    }

    pub(in crate::insights) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        work.check()?;
        Ok(size_of::<Self>().saturating_add(self.directory.capacity()))
    }

    fn remaining<'a>(&self, held: usize, work: &Work<'a>) -> Result<Work<'a>> {
        work.check()?;
        Ok(Work {
            max_bytes: work
                .max_bytes
                .checked_sub(
                    self.retained_bytes(work)?
                        .saturating_add(held)
                        .saturating_add(self.directory.capacity().saturating_mul(3))
                        .saturating_add(IO_SCRATCH),
                )
                .ok_or(topics::Error::Budget)?,
            ..*work
        })
    }

    pub(in crate::insights) fn list(&self, work: &Work<'_>) -> Result<Vec<SavedQuestion>> {
        let child = self.remaining(0, work)?;
        let _lock = files::lock(&self.directory, &child)?;
        self.all(&child)
    }

    pub(in crate::insights) fn save(
        &self,
        value: &SavedQuestion,
        work: &Work<'_>,
    ) -> Result<SavedQuestion> {
        validate_question(value, work)?;
        let child = self.remaining(retained_bytes(value, work)?, work)?;
        let _lock = files::lock(&self.directory, &child)?;
        let mut rows = self.all(&child)?;
        let mut held = rows.capacity().saturating_mul(size_of::<SavedQuestion>());
        for row in &rows {
            held = held.saturating_add(
                retained_bytes(row, &child)?.saturating_sub(size_of::<SavedQuestion>()),
            );
        }
        let next = Work {
            max_bytes: child
                .max_bytes
                .checked_sub(held)
                .ok_or(topics::Error::Budget)?,
            ..child
        };
        // The first normalized superset wins in released newest-first order.
        let mut matched = None;
        for (index, row) in rows.iter().enumerate() {
            if wording::subset(&value.phrasings, &row.phrasings, &next)? {
                matched = Some(index);
                break;
            }
        }
        child.check()?;
        if let Some(index) = matched {
            // These are newly read owned records. Return the selected one,
            // as Python does, without cloning it while all others are live.
            return Ok(rows.swap_remove(index));
        }
        drop(rows);
        let next = child;
        let path = files::path(&self.directory, &value.id)?;
        if path.exists() {
            return Err(Error::Conflict);
        }
        if self.count(&next)? >= MAX_QUESTIONS {
            return Err(Error::Limit("Too many questions are saved."));
        }
        // Released questions impose a read cap, not a write cap. In
        // particular an unconstrained saved_at can produce a file that a
        // later list skips. Actual request/Work admission still bounds it.
        let raw = files::encode(value, 0, usize::MAX, &next)?;
        next.allocation(raw.capacity().saturating_add(retained_bytes(value, &next)?))?;
        next.check()?;
        platform::durable::replace(&path, &raw)?;
        Ok(value.clone())
    }

    pub(in crate::insights) fn delete(&self, id: &str, work: &Work<'_>) -> Result<()> {
        let child = self.remaining(id.len(), work)?;
        let path = files::path(&self.directory, id)?;
        let _lock = files::lock(&self.directory, &child)?;
        child.check()?;
        disk::remove(&path, &self.directory)?;
        Ok(())
    }
}

pub(in crate::insights) fn validate_question(value: &SavedQuestion, work: &Work<'_>) -> Result<()> {
    work.check()?;
    files::valid_id(&value.id)?;
    if value.format_version != 1 || !(1..=7).contains(&value.phrasings.len()) {
        return Err(Error::InvalidDefinition(
            "Unsupported saved question shape.",
        ));
    }
    for phrase in &value.phrasings {
        if !(1..=500).contains(&phrase.chars().take(501).count())
            || phrase
                .chars()
                .all(super::super::analysis::prepare::python::space)
        {
            return Err(Error::InvalidDefinition(
                "Write a question of 1 to 500 characters.",
            ));
        }
    }
    Ok(())
}

pub(in crate::insights) fn validate(action: &Action, work: &Work<'_>) -> Result<()> {
    work.check()?;
    match action {
        Action::List => Ok(()),
        Action::Save { question } => validate_question(question, work),
        Action::Delete { id } => files::valid_id(id),
    }
}

/// Header plus actual owned capacities, including unused phrasing slots.
pub(in crate::insights) fn retained_bytes(value: &SavedQuestion, work: &Work<'_>) -> Result<usize> {
    let mut bytes = size_of::<SavedQuestion>()
        .saturating_add(value.id.capacity())
        .saturating_add(value.saved_at.capacity())
        .saturating_add(
            value
                .phrasings
                .capacity()
                .saturating_mul(size_of::<String>()),
        );
    for phrase in &value.phrasings {
        work.check()?;
        bytes = bytes.saturating_add(phrase.capacity());
    }
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(in crate::insights) fn request_bytes(value: &Action, work: &Work<'_>) -> Result<usize> {
    let bytes = size_of::<Action>().saturating_add(match value {
        Action::List => 0,
        Action::Delete { id } => id.capacity(),
        Action::Save { question } => retained_bytes(question, work)?,
    });
    work.allocation(bytes)?;
    Ok(bytes)
}

pub(in crate::insights) fn response_bytes(
    value: &mash_protocol::insights::questions::Questions,
    work: &Work<'_>,
) -> Result<usize> {
    let mut bytes = size_of_val(value).saturating_add(
        value
            .questions
            .capacity()
            .saturating_mul(size_of::<SavedQuestion>()),
    );
    for row in &value.questions {
        bytes = bytes
            .saturating_add(retained_bytes(row, work)?.saturating_sub(size_of::<SavedQuestion>()));
    }
    work.allocation(bytes)?;
    Ok(bytes)
}

//! Forget visits every scope, retaining unaffected paid score entries.
use super::{
    Error, FACTS_SUFFIX, Result, SCORES_BYTES, SCORES_SUFFIX, SavedReflection, SavedScores,
    WRITEUP_BYTES, Work, files, saved,
};
use mash_model::platform;
use std::{collections::BTreeSet, path::Path};

pub(in super::super) fn forget(
    reports: &Path,
    chats: &BTreeSet<&str>,
    records: &BTreeSet<&str>,
    work: &Work<'_>,
) -> Result<u64> {
    work.check()?;
    let directory = reports.join("reflections");
    if !directory.is_dir() {
        return Ok(0);
    }
    let _lock = files::lock(&directory, work)?;
    let entries = files::entries(&directory, work)?;
    let retained = entries
        .capacity()
        .saturating_mul(size_of::<std::path::PathBuf>())
        .saturating_add(
            entries
                .iter()
                .map(|path| path.as_os_str().len().saturating_mul(2))
                .sum::<usize>(),
        );
    let bounded = Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work
            .max_bytes
            .checked_sub(retained)
            .ok_or(super::topics::Error::Budget)?,
    };
    let work = &bounded;
    let mut removed = 0;
    for path in &entries {
        work.check()?;
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        // The original Python writer and the reused Rust durable helper have
        // different private prefixes. Both can retain forgotten text after a crash.
        if name.starts_with(".report-") || name.starts_with(".tmp") {
            platform::durable::remove_file(path)?;
        } else if name.ends_with(SCORES_SUFFIX) {
            removed += trim_scores(path, chats, work)?;
        } else if files::json(name)
            && (name.ends_with(FACTS_SUFFIX) || names(path, chats, records, work)?)
        {
            platform::durable::remove_file(path)?;
            removed += 1;
        }
    }
    if removed > 0 {
        platform::sync_directory(&directory)?;
    }
    Ok(removed)
}

fn names(
    path: &Path,
    chats: &BTreeSet<&str>,
    records: &BTreeSet<&str>,
    work: &Work<'_>,
) -> Result<bool> {
    let saved: Option<SavedReflection> = match files::read(path, WRITEUP_BYTES, work) {
        Ok(Some(raw)) => match saved::reflection(&raw, work) {
            Ok(saved) => Some(saved),
            Err(Error::Work(error)) => return Err(Error::Work(error)),
            Err(_) => None,
        },
        Ok(None) => return Ok(false),
        Err(Error::Work(error)) => return Err(Error::Work(error)),
        Err(_) => None,
    };
    let Some(saved) = saved else { return Ok(true) };
    match saved.validate(work) {
        Ok(()) => {}
        Err(Error::Work(error)) => return Err(Error::Work(error)),
        Err(_) => return Ok(true),
    }
    for chat in &saved.chats {
        work.check()?;
        if chats.contains(chat.chat_id.as_str()) {
            return Ok(true);
        }
    }
    for record in &saved.records {
        work.check()?;
        if records.contains(record.record_id.as_str()) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn trim_scores(path: &Path, chats: &BTreeSet<&str>, work: &Work<'_>) -> Result<u64> {
    let mut saved: SavedScores = match files::read(path, SCORES_BYTES, work) {
        Ok(Some(raw)) => {
            match saved::admit(&raw, work) {
                Ok(()) => {}
                Err(Error::Work(error)) => return Err(Error::Work(error)),
                Err(_) => {
                    platform::durable::remove_file(path)?;
                    return Ok(1);
                }
            }
            if let Ok(saved) = saved::decode::<SavedScores>(&raw) {
                saved
            } else {
                platform::durable::remove_file(path)?;
                return Ok(1);
            }
        }
        Ok(None) => return Ok(0),
        Err(Error::Work(error)) => return Err(Error::Work(error)),
        Err(_) => {
            platform::durable::remove_file(path)?;
            return Ok(1);
        }
    };
    match saved.validate(work) {
        Ok(()) => {}
        Err(Error::Work(error)) => return Err(Error::Work(error)),
        Err(_) => {
            work.check()?;
            platform::durable::remove_file(path)?;
            return Ok(1);
        }
    }
    let before = saved.pushback.scores.len();
    saved
        .pushback
        .scores
        .retain(|score| !chats.contains(score.reference.chat_id.as_str()));
    if saved.pushback.scores.len() == before {
        return Ok(0);
    }
    let raw = saved::encode(&saved, SCORES_BYTES, work)?;
    work.check()?;
    platform::durable::replace(path, &raw)?;
    Ok(1)
}

//! Lock and durable-file operations on the admitted blocking worker.
use super::{Error, FACTS_SUFFIX, Result, SCORES_SUFFIX, Work};
use mash_model::{file_lock::FileLock, platform};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(in super::super) fn lock(directory: &Path, work: &Work<'_>) -> Result<FileLock> {
    let limit = Instant::now()
        .checked_add(Duration::from_secs(10))
        .ok_or(Error::LockTimeout)?;
    loop {
        work.check()?;
        if let Some(lock) = platform::durable::lock(&directory.join(".lock"))? {
            return Ok(lock);
        }
        if Instant::now() >= limit {
            return Err(Error::LockTimeout);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(in super::super) fn read(
    path: &Path,
    limit: usize,
    work: &Work<'_>,
) -> Result<Option<Vec<u8>>> {
    work.check()?;
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if metadata.is_symlink() || !metadata.is_file() || metadata.len() > limit as u64 {
        return Err(Error::InvalidReflection(
            "A saved reflection must be a bounded regular file.",
        ));
    }
    work.allocation(
        usize::try_from(metadata.len())
            .map_err(|_| super::topics::Error::Budget)?
            .saturating_mul(2)
            .saturating_add(64 * 1024),
    )?;
    let raw = platform::durable::read(path, limit)?;
    work.check()?;
    Ok(Some(raw))
}

pub(super) fn count(directory: &Path, suffix: &str, work: &Work<'_>) -> Result<usize> {
    let mut count = 0;
    for entry in fs::read_dir(directory)? {
        work.check()?;
        let name = entry?.file_name();
        let Some(name) = name.to_str() else { continue };
        let relevant = if suffix == ".json" {
            json(name) && !name.ends_with(FACTS_SUFFIX) && !name.ends_with(SCORES_SUFFIX)
        } else {
            name.ends_with(suffix)
        };
        if relevant {
            count += 1;
        }
        if count >= super::ENTRIES {
            break;
        }
    }
    Ok(count)
}

/// Match Python's literal *.json, including a file named .json.
pub(super) fn json(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| extension == "json")
}

pub(super) fn entries(directory: &Path, work: &Work<'_>) -> Result<Vec<PathBuf>> {
    let mut entries = Vec::new();
    let mut retained = 0_usize;
    for entry in fs::read_dir(directory)? {
        work.check()?;
        let path = entry?.path();
        let size = path
            .as_os_str()
            .len()
            .saturating_mul(2)
            .saturating_add(size_of::<PathBuf>());
        retained = retained.saturating_add(size.saturating_add(1024));
        work.allocation(retained)?;
        entries
            .try_reserve_exact(1)
            .map_err(|_| super::topics::Error::Budget)?;
        entries.push(path);
    }
    Ok(entries)
}

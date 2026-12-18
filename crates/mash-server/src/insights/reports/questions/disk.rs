//! Wording files share the existing private lock and synced atomic replacement.
use super::{Error, MAX_BYTES, Result, SavedQuestion, Store, Work, files, retained_bytes, topics};
use mash_model::platform;
use std::{fs, io, path::Path};

fn json(path: &Path) -> bool {
    path.extension().is_some_and(|value| value == "json")
        || path.file_name().is_some_and(|value| value == ".json")
}

pub(super) fn remove(path: &Path, directory: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    // Exactly one sync, including a missing target. durable::remove_file
    // deliberately skips missing paths and cannot express this source policy.
    platform::sync_directory(directory)?;
    Ok(())
}

impl Store {
    pub(super) fn count(&self, work: &Work<'_>) -> Result<usize> {
        let mut count = 0;
        for entry in fs::read_dir(&self.directory)? {
            work.check()?;
            if json(&entry?.path()) {
                count += 1;
            }
            if count >= super::MAX_QUESTIONS {
                break;
            }
        }
        Ok(count)
    }

    pub(super) fn all(&self, work: &Work<'_>) -> Result<Vec<SavedQuestion>> {
        let mut rows = Vec::new();
        let mut held = 0_usize;
        for entry in fs::read_dir(&self.directory)? {
            work.check()?;
            let path = entry?.path();
            if !json(&path) {
                continue;
            }
            let child = Work {
                max_bytes: work
                    .max_bytes
                    .checked_sub(held.saturating_add(path.capacity()))
                    .ok_or(topics::Error::Budget)?,
                ..*work
            };
            let value = match read(&path, &child) {
                Ok(Some(value)) => value,
                Ok(None)
                | Err(Error::InvalidReport(_) | Error::InvalidDefinition(_) | Error::InvalidId) => {
                    continue;
                }
                Err(error) => return Err(error),
            };
            let heap = retained_bytes(&value, &child)?.saturating_sub(size_of::<SavedQuestion>());
            work.allocation(
                held.saturating_add(heap)
                    .saturating_add(size_of::<SavedQuestion>()),
            )?;
            let old_capacity = rows.capacity();
            rows.try_reserve_exact(1)
                .map_err(|_| topics::Error::Budget)?;
            rows.push(value);
            held = held.saturating_add(heap).saturating_add(
                rows.capacity()
                    .saturating_sub(old_capacity)
                    .saturating_mul(size_of::<SavedQuestion>()),
            );
            work.allocation(held)?;
        }
        sort(&mut rows, work)?;
        Ok(rows)
    }
}

fn read(path: &Path, work: &Work<'_>) -> Result<Option<SavedQuestion>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(value) => value,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if metadata.is_symlink() {
        return Err(Error::InvalidReport("A saved question cannot be read."));
    }
    if !metadata.is_file() {
        return Err(io::Error::other("a saved question is not a regular file").into());
    }
    if metadata.len() > MAX_BYTES as u64 {
        return Err(Error::InvalidReport("A saved question cannot be read."));
    }
    work.allocation(
        usize::try_from(metadata.len())
            .map_err(|_| topics::Error::Budget)?
            .saturating_mul(2)
            .saturating_add(64 * 1024),
    )?;
    let raw = match platform::durable::read(path, MAX_BYTES) {
        Ok(raw) => raw,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    files::decode_admission(&raw, work)?;
    let raw_value = serde_json::from_slice(&raw)
        .map_err(|_| Error::InvalidReport("A saved question cannot be read."))?;
    let value = super::decode(raw_value, work)?;
    if path.file_stem().and_then(|value| value.to_str()) != Some(value.id.as_str()) {
        return Err(Error::InvalidReport(
            "The saved question ID does not match its filename.",
        ));
    }
    work.allocation(raw.capacity().saturating_add(retained_bytes(&value, work)?))?;
    Ok(Some(value))
}

fn order(
    left: &SavedQuestion,
    right: &SavedQuestion,
    work: &Work<'_>,
) -> Result<std::cmp::Ordering> {
    // Ascending final order: descending literal date, then filename.
    for (left, right) in right
        .saved_at
        .as_bytes()
        .chunks(4096)
        .zip(left.saved_at.as_bytes().chunks(4096))
    {
        work.check()?;
        let order = left.cmp(right);
        if !order.is_eq() {
            return Ok(order);
        }
    }
    Ok(right
        .saved_at
        .len()
        .cmp(&left.saved_at.len())
        .then_with(|| left.id.cmp(&right.id)))
}

fn sort(rows: &mut [SavedQuestion], work: &Work<'_>) -> Result<()> {
    // In-place heapsort permits genuine interruption in long timestamp ties.
    for root in (0..rows.len() / 2).rev() {
        sift(rows, root, rows.len(), work)?;
    }
    for end in (1..rows.len()).rev() {
        rows.swap(0, end);
        sift(rows, 0, end, work)?;
    }
    Ok(())
}

fn sift(rows: &mut [SavedQuestion], mut root: usize, end: usize, work: &Work<'_>) -> Result<()> {
    while root.saturating_mul(2).saturating_add(1) < end {
        work.check()?;
        let mut child = root * 2 + 1;
        if child + 1 < end && order(&rows[child], &rows[child + 1], work)?.is_lt() {
            child += 1;
        }
        if !order(&rows[root], &rows[child], work)?.is_lt() {
            break;
        }
        rows.swap(root, child);
        root = child;
    }
    Ok(())
}

//! Forget scans every scope and discards unreadable copies and crash leftovers.
use super::{StorageError as Error, StorageResult as Result, Store, Work, store};
use mash_model::platform;
use std::{collections::BTreeSet, fs, path::Path};

pub(in crate::insights::reflection) fn forget(
    reports: &Path,
    chats: &BTreeSet<&str>,
    records: &BTreeSet<&str>,
    work: &Work<'_>,
) -> Result<u64> {
    work.check()?;
    let directory = reports.join("sections");
    if !directory.is_dir() {
        return Ok(0);
    }
    let store = Store { directory };
    let _lock = store::lock(&store.directory, work)?;
    let mut removed = 0;
    for entry in fs::read_dir(&store.directory)? {
        work.check()?;
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let path = entry.path();
        if name.starts_with(".report-") || name.starts_with(".tmp") {
            platform::durable::remove_file(&path)?;
            continue;
        }
        if !super::files::json(name) {
            continue;
        }
        let discard = match store.read(&path, work) {
            Ok(Some(saved)) => {
                let mut discard = false;
                for chat in &saved.chats {
                    work.check()?;
                    discard |= chats.contains(chat.chat_id.as_str());
                }
                for record in &saved.records {
                    work.check()?;
                    discard |= records.contains(record.record_id.as_str());
                }
                discard
            }
            Ok(None) => false,
            Err(Error::Work(error)) => return Err(Error::Work(error)),
            Err(_) => true,
        };
        if discard {
            platform::durable::remove_file(&path)?;
            removed += 1;
        }
    }
    if removed > 0 {
        platform::sync_directory(&store.directory)?;
    }
    Ok(removed)
}

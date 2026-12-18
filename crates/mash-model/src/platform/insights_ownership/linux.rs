//! Descriptor-owned inventory: no pathname is followed after admission.
use super::Receipt;
use crate::file_lock::FileLock;
use rustix::fs::{self, AtFlags, Dir, Mode, OFlags, Stat};
use rustix::process::{Gid, Uid};
use std::{
    ffi::CString,
    fs::File,
    io::{self, Read, Write},
    time::{Duration, Instant},
};

const ROOT: &str = "/var/lib/mash-insights";
const RECEIPT: &str = ".mash-report-owner-v1.json";
const TEMP: &str = ".mash-report-owner-v1.tmp";
const LIMIT: usize = 16_384;
const DEPTH: usize = 64;
const CURRENT: u32 = 10001;
const LEGACY: u32 = 10002;
const OPEN: OFlags = OFlags::RDONLY
    .union(OFlags::CLOEXEC)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK);

struct Entry {
    file: File,
    original: Stat,
    parent: Option<usize>,
    name: CString,
    depth: usize,
}

fn refuse(message: &'static str) -> io::Error {
    io::Error::other(message)
}
fn check(deadline: Instant) -> io::Result<()> {
    if Instant::now() >= deadline {
        return Err(refuse(
            "Insights ownership handoff deadline exceeded; writers remain stopped",
        ));
    }
    Ok(())
}
fn directory(stat: &Stat) -> bool {
    fs::FileType::from_raw_mode(stat.st_mode) == fs::FileType::Directory
}
fn admissible(stat: &Stat, root: bool, temporary: bool) -> io::Result<()> {
    let kind = fs::FileType::from_raw_mode(stat.st_mode);
    if !matches!(kind, fs::FileType::Directory | fs::FileType::RegularFile)
        || (kind == fs::FileType::RegularFile && stat.st_nlink != 1)
        || stat.st_mode & 0o7000 != 0
        || !(stat.st_uid == CURRENT
            || stat.st_uid == LEGACY
            || ((root || temporary) && stat.st_uid == 0))
        || !(stat.st_gid == CURRENT
            || stat.st_gid == LEGACY
            || ((root || temporary) && stat.st_gid == 0))
        || (temporary && (kind != fs::FileType::RegularFile || stat.st_mode & 0o777 != 0o600))
    {
        return Err(refuse(
            "Insights volume contains an unsupported owner, link, type or permission bit",
        ));
    }
    Ok(())
}

fn inventory(root: &File, deadline: Instant) -> io::Result<Vec<Entry>> {
    let original = fs::fstat(root)?;
    admissible(&original, true, false)?;
    if !directory(&original) {
        return Err(refuse("Insights volume root is not a directory"));
    }
    let mut entries = vec![Entry {
        file: root.try_clone()?,
        original,
        parent: None,
        name: CString::default(),
        depth: 0,
    }];
    let mut cursor = 0;
    let mut data_entries = 1;
    while cursor < entries.len() {
        check(deadline)?;
        if directory(&entries[cursor].original) {
            let mut reader = Dir::read_from(&entries[cursor].file)?;
            while let Some(row) = reader.read() {
                check(deadline)?;
                let row = row?;
                let name = row.file_name();
                if matches!(name.to_bytes(), b"." | b"..") {
                    continue;
                }
                let artifact = cursor == 0
                    && matches!(name.to_bytes(), value if value == TEMP.as_bytes() || value == RECEIPT.as_bytes());
                if !artifact {
                    data_entries += 1;
                }
                if data_entries > LIMIT
                    || entries.len() >= LIMIT + 2
                    || entries[cursor].depth >= DEPTH
                {
                    return Err(refuse(
                        "Insights volume exceeds the 16384-entry or 64-level handoff limit",
                    ));
                }
                let before = fs::statat(&entries[cursor].file, name, AtFlags::SYMLINK_NOFOLLOW)?;
                let temporary = cursor == 0 && name.to_bytes() == TEMP.as_bytes();
                if artifact
                    && (directory(&before)
                        || before.st_size > 256
                        || before.st_mode & 0o777 != 0o600)
                {
                    return Err(refuse("Invalid private Insights handoff receipt file"));
                }
                admissible(&before, false, temporary)?;
                if before.st_dev != original.st_dev {
                    return Err(refuse("Insights volume contains another filesystem"));
                }
                let file = File::from(fs::openat(
                    &entries[cursor].file,
                    name,
                    OPEN,
                    Mode::empty(),
                )?);
                let after = fs::fstat(&file)?;
                admissible(&after, false, temporary)?;
                if after.st_ino != before.st_ino || after.st_dev != before.st_dev {
                    return Err(refuse("Insights volume changed during preflight"));
                }
                entries.push(Entry {
                    file,
                    original: after,
                    parent: Some(cursor),
                    name: name.to_owned(),
                    depth: entries[cursor].depth + 1,
                });
            }
        }
        cursor += 1;
    }
    verify(&entries, deadline)?;
    Ok(entries)
}

fn verify(entries: &[Entry], deadline: Instant) -> io::Result<()> {
    for row in entries {
        check(deadline)?;
        verify_row(row, entries)?;
    }
    Ok(())
}

fn verify_row(row: &Entry, entries: &[Entry]) -> io::Result<Stat> {
    let current = fs::fstat(&row.file)?;
    admissible(
        &current,
        row.parent.is_none(),
        row.parent == Some(0) && row.name.to_bytes() == TEMP.as_bytes(),
    )?;
    if current.st_dev != row.original.st_dev
        || current.st_ino != row.original.st_ino
        || current.st_mode != row.original.st_mode
        || current.st_size != row.original.st_size
        || current.st_mtime != row.original.st_mtime
        || current.st_mtime_nsec != row.original.st_mtime_nsec
        || current.st_nlink != row.original.st_nlink
    {
        return Err(refuse("Insights volume changed during ownership handoff"));
    }
    if let Some(parent) = row.parent {
        let named = fs::statat(
            &entries[parent].file,
            row.name.as_c_str(),
            AtFlags::SYMLINK_NOFOLLOW,
        )?;
        if named.st_dev != current.st_dev || named.st_ino != current.st_ino {
            return Err(refuse(
                "Insights volume entry was replaced during ownership handoff",
            ));
        }
    }
    Ok(current)
}

fn handoff(
    root: File,
    deadline: Instant,
    mut before_change: impl FnMut(usize) -> io::Result<()>,
) -> io::Result<Receipt> {
    let guard = FileLock::try_exclusive(root)?
        .ok_or_else(|| refuse("Another Insights ownership handoff is running"))?;
    let entries = inventory(guard.file(), deadline)?;
    let mut receipt = Receipt {
        version: 1,
        owner: CURRENT,
        entries: entries.len(),
        changed: 0,
    };
    // Fds stay open through the full preflight and all mutations. A renamed or
    // replaced pathname cannot redirect fchown onto a different file.
    for (index, row) in entries.iter().enumerate().rev() {
        check(deadline)?;
        before_change(index)?;
        let current = verify_row(row, &entries)?;
        if current.st_uid != CURRENT || current.st_gid != CURRENT {
            fs::fchown(
                &row.file,
                Some(Uid::from_raw(CURRENT)),
                Some(Gid::from_raw(CURRENT)),
            )?;
            fs::fsync(&row.file)?;
            receipt.changed += 1;
        }
    }
    verify(&entries, deadline)?;
    publish(guard.file(), &receipt)?;
    Ok(receipt)
}

fn publish(root: &File, receipt: &Receipt) -> io::Result<()> {
    // A previous interruption may leave only this fixed private helper temp.
    match fs::unlinkat(root, TEMP, AtFlags::empty()) {
        Ok(()) | Err(rustix::io::Errno::NOENT) => {}
        Err(error) => return Err(error.into()),
    }
    let mut file = File::from(fs::openat(
        root,
        TEMP,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::RUSR | Mode::WUSR,
    )?);
    fs::fchown(
        &file,
        Some(Uid::from_raw(CURRENT)),
        Some(Gid::from_raw(CURRENT)),
    )?;
    serde_json::to_writer(&mut file, receipt)?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    fs::renameat(root, TEMP, root, RECEIPT)?;
    fs::fsync(root)?;
    Ok(())
}

pub(super) fn run() -> io::Result<Receipt> {
    if !rustix::process::geteuid().is_root() {
        return Err(refuse(
            "Insights volume ownership handoff requires its isolated root maintenance container",
        ));
    }
    let mut mounts = String::new();
    File::open("/proc/self/mountinfo")?
        .take(1024 * 1024 + 1)
        .read_to_string(&mut mounts)?;
    if mounts.len() > 1024 * 1024
        || !mounts
            .lines()
            .any(|line| line.split_ascii_whitespace().nth(4) == Some(ROOT))
    {
        return Err(refuse(
            "Insights ownership handoff requires the fixed mounted Insights volume",
        ));
    }
    let root = File::from(fs::open(ROOT, OPEN | OFlags::DIRECTORY, Mode::empty())?);
    handoff(root, Instant::now() + Duration::from_secs(120), |_| Ok(()))
}

#[cfg(test)]
mod tests;

//! Blocking bounded files, the existing private lock and synced replacements.
use super::{Error, MAX_BYTES, MAX_REPORTS, Result, Saved, Store, Work, bounds, shape, topics};
use mash_model::{file_lock::FileLock, platform};
use serde::Serialize;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(super) fn path(directory: &Path, id: &str) -> Result<PathBuf> {
    valid_id(id)?;
    Ok(directory.join(format!("{id}.json")))
}

pub(super) fn valid_id(id: &str) -> Result<()> {
    if id.len() != 32
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(Error::InvalidId);
    }
    Ok(())
}

pub(super) fn identifier() -> Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    bytes[6] = (bytes[6] & 15) | 64;
    bytes[8] = (bytes[8] & 63) | 128;
    let mut output = String::with_capacity(32);
    for byte in bytes {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 15)]));
    }
    Ok(output)
}

pub(super) fn lock(directory: &Path, work: &Work<'_>) -> Result<FileLock> {
    let path = directory.join(".lock");
    if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_symlink()) {
        return Err(Error::InvalidReport(
            "A saved report lock cannot be a symbolic link.",
        ));
    }
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        work.check()?;
        if let Some(lock) = platform::durable::lock(&path)? {
            return Ok(lock);
        }
        if Instant::now() >= until {
            return Err(Error::LockTimeout);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn json(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "json")
        || path.file_name().is_some_and(|name| name == ".json")
}

pub(super) fn count(directory: &Path, work: &Work<'_>) -> Result<usize> {
    let mut count = 0;
    for entry in fs::read_dir(directory)? {
        work.check()?;
        if json(&entry?.path()) {
            count += 1;
        }
        if count >= MAX_REPORTS {
            break;
        }
    }
    Ok(count)
}

pub(super) fn paths(directory: &Path, work: &Work<'_>) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let mut held = 0_usize;
    for entry in fs::read_dir(directory)? {
        work.check()?;
        let path = entry?.path();
        if !json(&path) {
            continue;
        }
        if paths.len() == MAX_REPORTS {
            return Err(Error::Limit("Too many saved reports."));
        }
        held = held
            .saturating_add(path.capacity())
            .saturating_add(size_of::<PathBuf>());
        work.allocation(held)?;
        paths
            .try_reserve_exact(1)
            .map_err(|_| topics::Error::Budget)?;
        paths.push(path);
    }
    paths.sort_unstable();
    Ok(paths)
}

/// Admit the raw buffer plus a conservative typed JSON decode bound before
/// Serde allocates. Count structural tokens outside strings, not text length
/// alone: a large SQL string and millions of tiny array elements differ.
pub(super) fn decode_admission(raw: &Vec<u8>, work: &Work<'_>) -> Result<()> {
    decode_bytes(raw, raw.capacity(), work)
}

/// Same concrete decode bound for a borrowed JSON subtree. Its caller also
/// retains the surrounding owned request buffer under aggregate admission.
pub(super) fn decode_bytes(raw: &[u8], retained: usize, work: &Work<'_>) -> Result<()> {
    let mut quoted = false;
    let mut escaped = false;
    let mut tokens = 0_usize;
    for (index, byte) in raw.iter().enumerate() {
        if index % 4096 == 0 {
            work.check()?;
        }
        if quoted {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                quoted = false;
            }
        } else if *byte == b'"' {
            quoted = true;
            tokens = tokens.saturating_add(1);
        } else if matches!(byte, b'{' | b'[' | b',' | b':') {
            tokens = tokens.saturating_add(1);
        }
    }
    work.allocation(
        retained.saturating_add(
            raw.len()
                .saturating_mul(3)
                .saturating_add(tokens.saturating_mul(512))
                .saturating_add(64 * 1024),
        ),
    )?;
    Ok(())
}

impl Store {
    pub(super) fn read(&self, id: &str, work: &Work<'_>) -> Result<Saved> {
        work.check()?;
        let path = path(&self.directory, id)?;
        let metadata = fs::symlink_metadata(&path).map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                Error::NotFound
            } else {
                error.into()
            }
        })?;
        if metadata.is_symlink() {
            return Err(Error::InvalidReport(
                "A saved report cannot be a symbolic link.",
            ));
        }
        if metadata.len() > MAX_BYTES as u64 {
            return Err(Error::InvalidReport(
                "The saved report exceeds the size limit.",
            ));
        }
        work.allocation(
            usize::try_from(metadata.len())
                .map_err(|_| topics::Error::Budget)?
                .saturating_mul(2)
                .saturating_add(64 * 1024),
        )?;
        let raw = platform::durable::read(&path, MAX_BYTES)?;
        decode_admission(&raw, work)?;
        let mut saved: Saved = serde_json::from_slice(&raw)
            .map_err(|_| Error::InvalidReport("The saved report format is unsupported."))?;
        work.check()?;
        shape::saved(&saved, id, work)?;
        // Historical files may carry a result. Validate it, then drop it;
        // no disk materialization is adopted as a current source-bound result.
        saved.result = None;
        saved.needs_refresh = true;
        work.allocation(bounds::saved(&saved, work)?.saturating_add(raw.capacity()))?;
        Ok(saved)
    }

    pub(super) fn write(&self, saved: &Saved, work: &Work<'_>) -> Result<()> {
        #[derive(Serialize)]
        struct Disk<'a> {
            format_version: u32,
            id: &'a str,
            revision: u64,
            created_at: &'a str,
            updated_at: &'a str,
            definition: &'a super::Definition,
        }
        let value = Disk {
            format_version: saved.format_version,
            id: &saved.id,
            revision: saved.revision,
            created_at: &saved.created_at,
            updated_at: &saved.updated_at,
            definition: &saved.definition,
        };
        let held = bounds::saved(saved, work)?;
        let raw = encode(&value, held, MAX_BYTES, work)?;
        platform::durable::replace(&path(&self.directory, &saved.id)?, &raw)?;
        Ok(())
    }
}

/// Same bounded typed JSON writer for chart and document definitions.
pub(super) fn encode(
    value: &impl Serialize,
    held: usize,
    limit: usize,
    work: &Work<'_>,
) -> Result<Vec<u8>> {
    let mut output = Output {
        count: 0,
        bytes: None,
        work,
        held,
        interrupted: None,
        overflow: false,
        limit,
    };
    serde_json::to_writer(&mut output, &value).map_err(|_| output.failure())?;
    let length = output.count;
    work.allocation(held.saturating_add(length))?;
    let mut raw = Vec::new();
    raw.try_reserve_exact(length)
        .map_err(|_| topics::Error::Budget)?;
    work.allocation(held.saturating_add(raw.capacity()))?;
    output.count = 0;
    output.bytes = Some(raw);
    serde_json::to_writer(&mut output, &value).map_err(|_| output.failure())?;
    work.check()?;
    let raw = output
        .bytes
        .ok_or(Error::InvalidReport("The report could not be encoded."))?;
    Ok(raw)
}

struct Output<'a, 'b> {
    count: usize,
    bytes: Option<Vec<u8>>,
    work: &'a Work<'b>,
    held: usize,
    interrupted: Option<topics::Error>,
    overflow: bool,
    limit: usize,
}
impl Output<'_, '_> {
    fn failure(&self) -> Error {
        if let Some(error) = self.interrupted {
            Error::Work(error)
        } else if self.overflow {
            Error::Limit("The report exceeds the saved-result size limit.")
        } else {
            Error::InvalidReport("The report could not be encoded.")
        }
    }
}
impl Write for Output<'_, '_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        for chunk in data.chunks(4096) {
            if let Err(error) = self.work.check() {
                self.interrupted = Some(error);
                return Err(io::Error::other("report work stopped"));
            }
            self.count = self.count.saturating_add(chunk.len());
            if self.count > self.limit {
                self.overflow = true;
                return Err(io::Error::other("report size limit"));
            }
            if let Err(error) = self.work.allocation(self.held.saturating_add(self.count)) {
                self.interrupted = Some(error);
                return Err(io::Error::other("report allocation refused"));
            }
            if let Some(bytes) = &mut self.bytes {
                bytes.extend_from_slice(chunk);
            }
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

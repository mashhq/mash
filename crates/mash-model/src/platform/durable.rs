//! Private filesystem operations with explicit persistence ordering.
use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::Path,
};

pub fn directory(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    super::private_directory(&mut builder);
    builder.create(path)
}

pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("file has no parent"))?;
    directory(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    super::sync_directory(parent)
}

pub fn read(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("state path is not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other("state file exceeds its byte limit"));
    }
    Ok(bytes)
}

/// Open exactly the retained prefix of a regular file, within a byte bound.
pub fn prefix(path: &Path, length: u64, limit: u64) -> io::Result<io::Take<fs::File>> {
    let file = fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || length > limit || metadata.len() < length {
        return Err(io::Error::other("invalid retained file length"));
    }
    Ok(file.take(length))
}

/// Discard an unfinished tail and durably append to a retained regular file.
/// The caller publishes the new retained length only after this succeeds.
pub fn append(path: &Path, retained: u64, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new().write(true).open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() < retained {
        return Err(io::Error::other("retained file was truncated"));
    }
    file.set_len(retained)?;
    file.seek(io::SeekFrom::End(0))?;
    file.write_all(bytes)?;
    file.sync_all()
}

pub fn lock(path: &Path) -> io::Result<Option<crate::file_lock::FileLock>> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    super::private_file(&mut options);
    crate::file_lock::FileLock::try_exclusive(options.open(path)?)
}

pub fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    super::sync_directory(
        path.parent()
            .ok_or_else(|| io::Error::other("file has no parent"))?,
    )
}

pub fn remove_directory(path: &Path) -> io::Result<()> {
    fs::remove_dir_all(path)?;
    super::sync_directory(
        path.parent()
            .ok_or_else(|| io::Error::other("directory has no parent"))?,
    )
}

pub fn publish_directory(from: &Path, to: &Path) -> io::Result<()> {
    super::sync_directory(from)?;
    fs::rename(from, to)?;
    super::sync_directory(
        to.parent()
            .ok_or_else(|| io::Error::other("directory has no parent"))?,
    )
}

pub fn directories(path: &Path) -> io::Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            paths.push(entry.path());
        }
    }
    paths.sort();
    Ok(paths)
}

/// A newly created private output directory, removed unless creation completes.
pub struct OutputDirectory {
    path: std::path::PathBuf,
    complete: bool,
}

impl OutputDirectory {
    pub fn create(path: &Path) -> io::Result<Self> {
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        directory(parent)?;
        let mut builder = fs::DirBuilder::new();
        super::private_directory(&mut builder);
        builder.create(path)?;
        Ok(Self {
            path: path.to_owned(),
            complete: false,
        })
    }

    pub fn keep(mut self) -> Self {
        self.complete = true;
        self
    }
}

impl Drop for OutputDirectory {
    fn drop(&mut self) {
        if !self.complete {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

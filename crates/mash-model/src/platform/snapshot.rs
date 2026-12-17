//! Durable copies of stopped service trees. Links are copied, never followed.
use std::os::unix::{
    ffi::OsStrExt,
    fs::{PermissionsExt, symlink},
};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

mod restore;
pub use restore::restore;

#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub bytes: u64,
    pub entries: u64,
    pub digest: String,
}

enum Mode<'a> {
    Measure,
    Inspect,
    Copy(&'a Path),
    Restore(&'a Path),
}
struct Walk<'a> {
    mode: Mode<'a>,
    skip: &'a [&'a Path],
    hash: blake3::Hasher,
    bytes: u64,
    entries: u64,
    links_within: Option<PathBuf>,
}

/// Canonical storage may not depend on files outside the copied storage tree.
pub fn contained_links(source: &Path) -> io::Result<()> {
    let mut walk = Walk {
        mode: Mode::Measure,
        skip: &[],
        hash: blake3::Hasher::new(),
        bytes: 0,
        entries: 0,
        links_within: Some(source.canonicalize()?),
    };
    if !fs::symlink_metadata(source)?.is_dir() {
        return Err(io::Error::other("storage root is not a directory"));
    }
    walk.visit(source, Path::new(""), 0)
}

pub fn measure(source: &Path, skip: &[&Path]) -> io::Result<u64> {
    Ok(walk(source, skip, Mode::Measure)?.bytes)
}

pub fn inspect(source: &Path, skip: &[&Path]) -> io::Result<Inventory> {
    walk(source, skip, Mode::Inspect)
}

/// `target` must not exist and its parent must be private to the operator.
/// Partial output stays at `target` on failure and is never a usable backup.
pub fn copy(source: &Path, target: &Path, skip: &[&Path]) -> io::Result<Inventory> {
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("snapshot target has no parent"))?
        .canonicalize()?;
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other("snapshot target has no name"))?;
    if parent.join(name).starts_with(source.canonicalize()?) {
        return Err(io::Error::other("snapshot target is inside its source"));
    }
    if target.try_exists()? {
        return Err(io::Error::other("snapshot target already exists"));
    }
    let result = walk(source, skip, Mode::Copy(target))?;
    super::sync_directory(
        target
            .parent()
            .ok_or_else(|| io::Error::other("snapshot target has no parent"))?,
    )?;
    Ok(result)
}

fn walk(source: &Path, skip: &[&Path], mode: Mode<'_>) -> io::Result<Inventory> {
    if !fs::symlink_metadata(source)?.is_dir() {
        return Err(io::Error::other("snapshot source is not a directory"));
    }
    let mut walk = Walk {
        mode,
        skip,
        hash: blake3::Hasher::new(),
        bytes: 0,
        entries: 0,
        links_within: None,
    };
    walk.hash.update(b"mash-native-snapshot-v1\0");
    walk.visit(source, Path::new(""), 0)?;
    Ok(Inventory {
        bytes: walk.bytes,
        entries: walk.entries,
        digest: walk.hash.finalize().to_hex().to_string(),
    })
}

impl Walk<'_> {
    fn field(&mut self, value: &[u8]) {
        self.hash.update(&(value.len() as u64).to_le_bytes());
        self.hash.update(value);
    }

    fn visit(&mut self, root: &Path, relative: &Path, depth: usize) -> io::Result<()> {
        if self.skip.contains(&relative) {
            return Ok(());
        }
        if depth > 64 || self.entries >= 2_000_000 {
            return Err(io::Error::other("snapshot inventory exceeds its bounds"));
        }
        self.entries += 1;
        let source = root.join(relative);
        let metadata = fs::symlink_metadata(&source)?;
        let kind = metadata.file_type();
        let destination = match self.mode {
            Mode::Copy(target) | Mode::Restore(target) => Some(target.join(relative)),
            _ => None,
        };
        self.field(relative.as_os_str().as_bytes());
        self.field(&(metadata.permissions().mode() & 0o7777).to_le_bytes());
        if kind.is_symlink() {
            if let Some(boundary) = &self.links_within
                && !source.canonicalize()?.starts_with(boundary)
            {
                return Err(io::Error::other("storage link leaves the snapshot tree"));
            }
            self.field(b"link");
            let link = fs::read_link(&source)?;
            self.field(link.as_os_str().as_bytes());
            if let Some(destination) = destination {
                symlink(link, destination)?;
            }
        } else if kind.is_dir() {
            self.field(b"directory");
            if let Some(destination) = &destination {
                let mut builder = fs::DirBuilder::new();
                super::private_directory(&mut builder);
                if matches!(self.mode, Mode::Restore(_))
                    && (relative.as_os_str().is_empty()
                        || self.skip.iter().any(|path| path.starts_with(relative)))
                {
                    if !fs::symlink_metadata(destination)?.is_dir() {
                        return Err(io::Error::other("restore ancestor is not a directory"));
                    }
                } else {
                    builder.create(destination)?;
                }
            }
            let remaining = usize::try_from(2_000_000 - self.entries)
                .map_err(|_| io::Error::other("snapshot inventory overflow"))?;
            let mut children = fs::read_dir(&source)?
                .take(remaining + 1)
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<io::Result<Vec<_>>>()?;
            if children.len() > remaining {
                return Err(io::Error::other("snapshot inventory exceeds its bounds"));
            }
            children.sort();
            for child in children {
                self.visit(root, &relative.join(child), depth + 1)?;
            }
            if let Some(destination) = destination {
                fs::set_permissions(&destination, metadata.permissions())?;
                super::sync_directory(&destination)?;
            }
        } else if kind.is_file() {
            self.field(b"file");
            self.field(&metadata.len().to_le_bytes());
            self.bytes = self
                .bytes
                .checked_add(metadata.len())
                .ok_or_else(|| io::Error::other("snapshot size overflow"))?;
            if !matches!(self.mode, Mode::Measure) {
                self.file(&source, destination.as_deref(), &metadata)?;
            }
        } else {
            return Err(io::Error::other("snapshot contains a special file"));
        }
        Ok(())
    }

    fn file(
        &mut self,
        source: &Path,
        destination: Option<&Path>,
        metadata: &fs::Metadata,
    ) -> io::Result<()> {
        let mut input = fs::File::open(source)?;
        let mut output = destination
            .map(|path| {
                let mut options = fs::OpenOptions::new();
                options.write(true).create_new(true);
                super::private_file(&mut options);
                options.open(path)
            })
            .transpose()?;
        let mut buffer = vec![0_u8; 64 * 1024];
        let mut copied = 0_u64;
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            copied = copied
                .checked_add(count as u64)
                .ok_or_else(|| io::Error::other("snapshot size overflow"))?;
            self.hash.update(&buffer[..count]);
            if let Some(output) = &mut output {
                output.write_all(&buffer[..count])?;
            }
        }
        if copied != metadata.len() {
            return Err(io::Error::other("snapshot source changed while copying"));
        }
        if let Some(output) = output {
            output.set_permissions(metadata.permissions())?;
            output.sync_all()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

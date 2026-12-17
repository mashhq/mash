//! Replace a stopped tree without replacing the inodes holding its locks.
use super::{Inventory, Mode, inspect, walk};
use std::{
    fs, io,
    path::{Component, Path},
};

/// Restore into the original service tree, preserving exactly `keep` and their
/// directory ancestors. The caller must hold the service's lifecycle locks and
/// durably block startup before calling. This operation is not atomic: any error
/// leaves startup blocked and the source untouched for operator recovery.
///
/// Both roots must be private real directories. `keep` consists of existing
/// regular lock/blocker files with normal relative paths. Its ancestors must
/// also be real directories in the source. Never pass an unverified backup.
pub fn restore(
    source: &Path,
    target: &Path,
    keep: &[&Path],
    expected: &Inventory,
) -> io::Result<Inventory> {
    for root in [source, target] {
        if !fs::symlink_metadata(root)?.is_dir() {
            return Err(io::Error::other("restore root is not a directory"));
        }
    }
    let source = source.canonicalize()?;
    let target = target.canonicalize()?;
    if source.starts_with(&target) || target.starts_with(&source) {
        return Err(io::Error::other("restore trees must not overlap"));
    }
    for path in keep {
        if path.as_os_str().is_empty()
            || path
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(io::Error::other("invalid preserved restore path"));
        }
        if !fs::symlink_metadata(target.join(path))?.is_file() {
            return Err(io::Error::other("preserved restore file is not regular"));
        }
        let mut parent = path.parent();
        while let Some(path) = parent {
            for root in [&source, &target] {
                if !fs::symlink_metadata(root.join(path))?.is_dir() {
                    return Err(io::Error::other("restore ancestor is not a directory"));
                }
            }
            parent = path.parent();
        }
    }
    if &inspect(&source, keep)? != expected {
        return Err(io::Error::other(
            "restore source does not match verified backup",
        ));
    }
    // Validate bounds and special-file absence before deleting any target data.
    super::measure(&target, keep)?;
    clear(&target, Path::new(""), keep)?;
    let copied = walk(&source, keep, Mode::Restore(&target))?;
    let verified = inspect(&target, keep)?;
    if copied != *expected || verified != *expected {
        return Err(io::Error::other("restored service verification failed"));
    }
    Ok(verified)
}

fn clear(root: &Path, relative: &Path, keep: &[&Path]) -> io::Result<()> {
    if keep.contains(&relative) {
        return Ok(());
    }
    let path = root.join(relative);
    if fs::symlink_metadata(&path)?.is_dir() {
        for entry in fs::read_dir(&path)? {
            clear(root, &relative.join(entry?.file_name()), keep)?;
        }
        if relative.as_os_str().is_empty() || keep.iter().any(|path| path.starts_with(relative)) {
            crate::platform::sync_directory(&path)?;
        } else {
            fs::remove_dir(&path)?;
        }
    } else {
        // Includes links: never follow one to data outside the service.
        fs::remove_file(&path)?;
    }
    Ok(())
}

//! Which `mash` the front runs, and how it tells that the file changed.
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The installed program the front starts its back ends from.
#[derive(Debug, Clone)]
pub(super) struct Program {
    pub path: PathBuf,
}

impl Program {
    /// `MASH_BIN` when it names a program, as the plugin's hooks read it;
    /// else the program the agent started, as it named it.
    ///
    /// Unlike the hooks, the front does not search `PATH` for another
    /// `mash`: an agent's registration names the installed program by its
    /// path (`init` writes it), while a `mash` found on `PATH` may be a
    /// different build. The path is kept as the agent wrote it, so a link
    /// such as `~/.local/bin/mash` is followed afresh at every check.
    pub fn installed() -> Self {
        let named = std::env::var_os("MASH_BIN")
            .and_then(|value| value.into_string().ok())
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        let path = named
            .or_else(|| started(std::env::args_os().next()))
            .or_else(|| std::env::current_exe().ok())
            .unwrap_or_else(|| PathBuf::from("mash"));
        Self { path }
    }

    /// What the file is now, or why it cannot be read.
    pub async fn identity(&self) -> Result<Identity, String> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || Identity::read(&path))
            .await
            .unwrap_or_else(|_| Err("the file check stopped".to_owned()))
    }
}

/// The program as the process was started: a path made absolute against the
/// directory it started in, or a bare name looked up on `PATH` as the
/// operating system did.
fn started(argument: Option<OsString>) -> Option<PathBuf> {
    let named = PathBuf::from(argument?);
    if named.components().count() > 1 {
        return std::env::current_dir()
            .ok()
            .map(|directory| directory.join(&named));
    }
    named.to_str().and_then(mash_app::core::setup::which)
}

/// A file's identity: what changes when the program is reinstalled.
///
/// The canonical target follows links, so repointing one counts. Size and
/// modification time change with any new build. Device and inode, on Unix,
/// change when an installer moves a new file into place. Windows has no
/// inode to compare, and a running `mash` there moves itself aside and
/// copies itself back, which keeps size and modification time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Identity {
    target: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    inode: (u64, u64),
}

impl Identity {
    fn read(path: &Path) -> Result<Self, String> {
        let target = std::fs::canonicalize(path)
            .map_err(|error| format!("cannot find {}: {error}", path.display()))?;
        let metadata = std::fs::metadata(&target)
            .map_err(|error| format!("cannot read {}: {error}", target.display()))?;
        #[cfg(unix)]
        let inode = {
            use std::os::unix::fs::MetadataExt;
            (metadata.dev(), metadata.ino())
        };
        Ok(Self {
            size: metadata.len(),
            modified: metadata.modified().ok(),
            target,
            #[cfg(unix)]
            inode,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_made_absolute_and_a_name_is_looked_up() {
        let relative = started(Some("bin/mash".into())).unwrap();
        assert!(relative.is_absolute());
        assert!(relative.ends_with("bin/mash"));
        assert_eq!(started(Some("no-such-mash-program-anywhere".into())), None);
        assert_eq!(started(None), None);
    }

    #[test]
    fn identity_changes_when_the_file_is_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mash");
        std::fs::write(&path, "one").unwrap();
        let first = Identity::read(&path).unwrap();
        assert_eq!(Identity::read(&path).unwrap(), first);
        let staged = directory.path().join("staged");
        std::fs::write(&staged, "build two").unwrap();
        std::fs::rename(&staged, &path).unwrap();
        assert_ne!(Identity::read(&path).unwrap(), first);
        std::fs::remove_file(&path).unwrap();
        assert!(Identity::read(&path).unwrap_err().contains("cannot find"));
    }
}

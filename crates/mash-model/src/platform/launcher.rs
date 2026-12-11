//! The path other programs are given to start this Mash again: an agent's
//! connection, a service definition, a repair a finding names.
//!
//! Some installations keep each build in a directory of its own and move a
//! link to the new one on an upgrade: Homebrew links `bin/mash` to
//! `Cellar/mash/VERSION/bin/mash`, and a layout such as
//! `~/.local/lib/mash/COMMIT/mash` behind `~/.local/bin/mash` does the same.
//! The running executable is then the build's own file, which the next
//! upgrade leaves behind, while the link is what stays current. Every other
//! installation (a developer build, the desktop app's bundled `mash`, a
//! package that replaces its file in place) is given as it is.
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};

/// The file `argument` (a process's first argument) names: itself when it
/// is a path, otherwise the program a PATH lookup finds for it. A program
/// started by bare name without a shell, as agents start `mash mcp`, has just
/// `mash` there, which Windows found as `mash.exe`, so the lookup also tries
/// the extensions Windows does.
pub fn invoked(argument: &Path, path: &OsStr, directory: &Path) -> Option<PathBuf> {
    if argument.components().count() > 1 || argument.is_absolute() {
        return Some(directory.join(argument));
    }
    std::env::split_paths(path)
        .map(|folder| folder.join(argument))
        .find(|candidate| directory.join(candidate).is_file())
        .or_else(|| super::find_program(&argument.to_string_lossy(), path, directory))
        .map(|found| directory.join(found))
}

/// Whether a folder on the way to `executable` is named for this build: its
/// `version` (`0.5.0`, `v0.5.0`, or Homebrew's `0.5.0_1` for a rebuilt
/// formula) or the start of its commit `revision`, seven characters or more.
/// Such a folder belongs to this build alone and an upgrade puts the next
/// build beside it.
pub fn versioned(executable: &Path, version: &str, revision: &str) -> bool {
    let mut folders = executable.parent().into_iter().flat_map(Path::components);
    folders.any(|component| {
        let Component::Normal(name) = component else {
            return false;
        };
        let Some(name) = name.to_str() else {
            return false;
        };
        let release = name.strip_prefix('v').unwrap_or(name);
        let rebuilt = release
            .strip_prefix(version)
            .and_then(|rest| rest.strip_prefix('_'))
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()));
        let commit = name.len() >= 7
            && name
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && revision.starts_with(name);
        (!version.is_empty() && (release == version || rebuilt)) || commit
    })
}

/// The link among `candidates` that stands for the build at `running` (its
/// resolved path): the first one that is a symbolic link, resolves to
/// `running`, and is not itself in a folder named for the build. `None`
/// unless `running` is [`versioned`].
pub fn stable_launcher(
    running: &Path,
    candidates: impl IntoIterator<Item = PathBuf>,
    version: &str,
    revision: &str,
) -> Option<PathBuf> {
    if !versioned(running, version, revision) {
        return None;
    }
    candidates.into_iter().find(|candidate| {
        std::fs::symlink_metadata(candidate).is_ok_and(|found| found.file_type().is_symlink())
            && std::fs::canonicalize(candidate).is_ok_and(|target| target == running)
            && !versioned(candidate, version, revision)
    })
}

/// This process's [`stable_launcher`]: the path it was started by, then each
/// `mash` on its PATH in lookup order, so a build started by its own path
/// still finds the link a terminal uses.
pub fn this_launcher(version: &str, revision: &str) -> Option<PathBuf> {
    let running = std::fs::canonicalize(std::env::current_exe().ok()?).ok()?;
    let directory = std::env::current_dir().ok()?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let started = std::env::args_os()
        .next()
        .and_then(|argument| invoked(Path::new(&argument), &path, &directory));
    let name = format!("mash{}", std::env::consts::EXE_SUFFIX);
    let listed = std::env::split_paths(&path)
        .map(|folder| directory.join(folder).join(&name))
        .collect::<Vec<_>>();
    stable_launcher(
        &running,
        started.into_iter().chain(listed),
        version,
        revision,
    )
}

/// The program to give others to start this Mash: [`this_launcher`] when
/// there is one, otherwise the running executable.
pub fn stable_executable(version: &str, revision: &str) -> std::io::Result<PathBuf> {
    match this_launcher(version, revision) {
        Some(launcher) => Ok(launcher),
        None => std::env::current_exe(),
    }
}

#[cfg(test)]
mod tests {
    use super::{invoked, versioned};
    use std::path::Path;

    const VERSION: &str = "0.5.0";
    const REVISION: &str = "831ad85c0f3b6a9e1f6e0d4c2b7a8e9f01234567";

    #[test]
    fn a_folder_named_for_the_build_is_versioned() {
        let named = |path: &str| versioned(Path::new(path), VERSION, REVISION);
        assert!(named("/home/sam/.local/lib/mash/831ad85c/mash"));
        assert!(named("/home/sam/.local/lib/mash/831ad85c0f3b/mash"));
        assert!(named("/opt/homebrew/Cellar/mash/0.5.0/bin/mash"));
        assert!(named("/opt/homebrew/Cellar/mash/0.5.0_1/bin/mash"));
        assert!(named("/opt/mash/v0.5.0/mash"));
        assert!(!named("/home/sam/.local/bin/mash"), "the link's own folder");
        assert!(!named("/opt/homebrew/bin/mash"));
        assert!(
            !named("/Applications/Mash.app/Contents/MacOS/mash"),
            "the app"
        );
        assert!(!named("/home/sam/src/mash/target/release/mash"), "a build");
        assert!(!named("/usr/bin/mash"));
        assert!(!named("/opt/mash/0.4.2/mash"), "another release");
        assert!(!named("/opt/mash/0.5.0_rc/mash"));
        assert!(
            !named("/home/sam/.local/lib/mash/2f9ef4d9/mash"),
            "another commit"
        );
        assert!(
            !named("/home/sam/.local/lib/mash/831ad8/mash"),
            "too short to say"
        );
        assert!(!named("/home/sam/.local/lib/mash/831AD85C/mash"));
        assert!(
            !named("/home/sam/0.5.0"),
            "the file's own name is not a folder"
        );
        assert!(!versioned(Path::new("/opt/mash/x/mash"), "", "unknown"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_versioned_build_stands_for_it() {
        use super::stable_launcher;
        use std::path::PathBuf;
        let root = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(root.path()).unwrap();
        let build = root.join("lib/mash/831ad85c/mash");
        let other = root.join("lib/mash/2f9ef4d9/mash");
        for file in [&build, &other] {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "a build").unwrap();
        }
        let bin = root.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let link = bin.join("mash");
        std::os::unix::fs::symlink(&build, &link).unwrap();
        let stale = root.join("stale/mash");
        std::fs::create_dir_all(stale.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&other, &stale).unwrap();
        let inner = root.join("lib/mash/831ad85c/again");
        std::os::unix::fs::symlink(&build, &inner).unwrap();
        let find =
            |candidates: Vec<PathBuf>| stable_launcher(&build, candidates, VERSION, REVISION);

        assert_eq!(find(vec![build.clone(), link.clone()]), Some(link.clone()));
        assert_eq!(
            find(vec![stale.clone(), inner, link.clone()]),
            Some(link.clone()),
            "a link to another build, or one inside the build's folder, is passed over"
        );
        assert_eq!(find(vec![build.clone()]), None, "no link: the build itself");
        // A build in a folder of no version is its own stable path, even
        // with a link to it (the desktop app's command on Linux).
        let app = root.join("app/mash");
        std::fs::create_dir_all(app.parent().unwrap()).unwrap();
        std::fs::write(&app, "the app").unwrap();
        let command = root.join("command");
        std::os::unix::fs::symlink(&app, &command).unwrap();
        assert_eq!(
            stable_launcher(&app, vec![command], VERSION, REVISION),
            None
        );
    }

    #[test]
    fn a_program_started_by_bare_name_is_found_as_the_lookup_found_it() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("bin");
        let name = if cfg!(windows) { "mash.exe" } else { "mash" };
        let program = folder.join(name);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(&program, "fixture").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = std::env::join_paths([root.path().join("empty"), folder.clone()]).unwrap();
        // As an agent starts `mash mcp` with no shell: only the bare name.
        assert_eq!(
            invoked(Path::new("mash"), &path, root.path()),
            Some(program.clone())
        );
        assert_eq!(
            invoked(Path::new(name), &path, root.path()),
            Some(program.clone())
        );
        assert_eq!(invoked(Path::new("other"), &path, root.path()), None);
        // A path is taken as it is, a relative one from the working directory.
        assert_eq!(invoked(&program, &path, root.path()), Some(program.clone()));
        assert_eq!(
            invoked(&Path::new("bin").join(name), &path, root.path()),
            Some(program)
        );
    }
}

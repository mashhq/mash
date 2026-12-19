//! Apply a Seatbelt profile before a separately installed reader starts.
use super::{Mount, Scratch};
use std::{
    ffi::{OsStr, OsString},
    fmt::Write as _,
    io,
    path::Path,
};
use tokio::process::Command;

const LAUNCHER: &str = "/usr/bin/sandbox-exec";

// Only system runtime files and the approved paths below are readable. The
// policy is inherited by children and has no network or Mach service grants.
const PROFILE: &str = r#"
(version 1)
(deny default)
(allow process-exec process-fork)
(allow signal (target self))
(allow sysctl-read)
(allow file-read* (literal "/") (literal "/private/etc/localtime"))
(allow file-read* file-map-executable
    (subpath "/bin")
    (subpath "/usr/bin")
    (subpath "/usr/lib")
    (subpath "/usr/libexec")
    (subpath "/usr/share")
    (subpath "/Library/Apple/System/Library")
    (subpath "/Library/Apple/usr/lib")
    (subpath "/System/Library"))
(allow file-read* (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom"))
(allow file-write-data (literal "/dev/null"))
(allow file-read* file-write* (subpath (param "SCRATCH")))
"#;

pub(super) fn command(
    mounts: &[Mount],
    program: &Path,
    args: &[OsString],
) -> io::Result<(Command, Scratch)> {
    let launcher = Path::new(LAUNCHER);
    if !launcher.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "separately installed connectors require macOS sandbox-exec",
        ));
    }
    let directory = tempfile::Builder::new()
        .prefix("mash-connector-")
        .tempdir()?;
    let path = directory.path().canonicalize()?;
    let mut profile = String::from(PROFILE);
    let mut command = super::super::command(launcher);
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &path)
        .env("TMPDIR", &path)
        .current_dir(&path);
    parameter(&mut command, "SCRATCH", path.as_os_str());

    for (index, mount) in mounts.iter().enumerate() {
        let Some(source) = &mount.source else {
            continue;
        };
        let key = format!("READ{index}");
        let filter = if source.directory {
            "subpath"
        } else {
            "literal"
        };
        // Only generated keys enter the profile grammar. Paths and executable
        // arguments travel as individual OS strings.
        writeln!(
            profile,
            "(allow file-read* file-map-executable ({filter} (param \"{key}\")))"
        )
        .map_err(io::Error::other)?;
        parameter(&mut command, &key, source.path.as_os_str());
    }
    command
        .arg("-p")
        .arg(profile)
        .arg("--")
        .arg(program)
        .args(args);
    Ok((
        command,
        Scratch {
            cache: Some(path.join("parse-cache")),
            _directory: Some(directory),
        },
    ))
}

fn parameter(command: &mut Command, key: &str, value: &OsStr) {
    let mut assignment = OsString::from(key);
    assignment.push("=");
    assignment.push(value);
    command.arg("-D").arg(assignment);
}

#[cfg(test)]
mod tests;

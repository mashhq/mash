//! A restricted namespace for separately installed connectors.
use std::{
    ffi::OsString,
    io,
    path::{Path, PathBuf},
    process::ExitStatus,
};
use tokio::process::Command;

#[cfg(target_os = "macos")]
mod macos;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sandbox {
    #[cfg(windows)]
    connector_id: String,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    package: PathBuf,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    runtime_paths: Vec<PathBuf>,
}

impl Sandbox {
    pub fn new(connector_id: &str, package: PathBuf, runtime_paths: Vec<PathBuf>) -> Self {
        #[cfg(not(windows))]
        let _ = connector_id;
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let _ = (package, runtime_paths);
        Self {
            #[cfg(windows)]
            connector_id: connector_id.to_owned(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            package,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            runtime_paths,
        }
    }

    pub fn mounts(&self, roots: &[PathBuf]) -> io::Result<Mounts> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            std::iter::once(self.package.as_path())
                .chain(self.runtime_paths.iter().chain(roots).map(PathBuf::as_path))
                .map(Mount::resolve)
                .collect::<Result<Vec<_>, _>>()
                .map(Mounts)
        }
        #[cfg(windows)]
        {
            super::windows::ApprovedPaths::resolve(
                &self.connector_id,
                &self.package,
                &self.runtime_paths,
                roots,
            )
            .map(|paths| Mounts(Some(paths)))
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            let _ = roots;
            Ok(Mounts::default())
        }
    }
    pub fn watch_paths(&self, roots: &[PathBuf]) -> Vec<PathBuf> {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        {
            std::iter::once(&self.package)
                .chain(self.runtime_paths.iter().chain(roots))
                .flat_map(|path| {
                    let target = path.canonicalize().ok().filter(|target| target != path);
                    std::iter::once(path.clone()).chain(target)
                })
                .collect()
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            let _ = roots;
            Vec::new()
        }
    }
}

/// A change of mount identity requires a new process. A bind mount to a
/// file keeps the old inode when its producer atomically replaces the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mounts(
    #[cfg(any(target_os = "linux", target_os = "macos"))] Vec<Mount>,
    #[cfg(windows)] Option<super::windows::ApprovedPaths>,
);

/// Keep a launch's writable directory until the child and its pipes are dropped.
#[derive(Default)]
pub struct Scratch {
    cache: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    _directory: Option<tempfile::TempDir>,
}

impl Scratch {
    #[cfg(windows)]
    pub(super) fn with_cache(cache: PathBuf) -> Self {
        Self { cache: Some(cache) }
    }

    pub fn parse_cache_directory(&self, directory: PathBuf) -> PathBuf {
        self.cache.clone().unwrap_or(directory)
    }
}

impl Mounts {
    pub async fn spawn(
        &self,
        program: &Path,
        args: &[OsString],
    ) -> io::Result<(super::Spawned, Scratch)> {
        #[cfg(windows)]
        if let Some(paths) = self.0.clone() {
            let program = program.to_owned();
            let args = args.to_vec();
            return tokio::task::spawn_blocking(move || paths.launch(&program, &args))
                .await
                .map_err(io::Error::other)?;
        }
        std::future::ready(
            self.command(program, args)
                .and_then(|(command, scratch)| super::spawn(command).map(|child| (child, scratch))),
        )
        .await
    }

    pub fn exit_reason(&self, status: ExitStatus) -> String {
        #[cfg(target_os = "linux")]
        if !self.0.is_empty() && status.code() == Some(128 + rustix::process::Signal::XCPU.as_raw())
        {
            return format!(
                "sandboxed connector exited ({status}, possible CPU limit termination)"
            );
        }
        super::exit_reason(status)
    }

    pub fn command(&self, program: &Path, args: &[OsString]) -> io::Result<(Command, Scratch)> {
        #[cfg(target_os = "linux")]
        if !self.0.is_empty() {
            return self.linux_command(program, args).map(|command| {
                let scratch = Scratch {
                    cache: Some(Path::new(SCRATCH).join("parse-cache")),
                };
                (command, scratch)
            });
        }
        #[cfg(target_os = "macos")]
        if !self.0.is_empty() {
            return macos::command(&self.0, program, args);
        }
        let mut command = super::command(program);
        command.args(args);
        Ok((command, Scratch::default()))
    }
}

#[cfg(target_os = "linux")]
const BWRAP: &str = "/usr/bin/bwrap";
#[cfg(target_os = "linux")]
const SCRATCH: &str = "/run/mash-connector";

#[cfg(target_os = "linux")]
impl Mounts {
    fn linux_command(&self, program: &Path, args: &[OsString]) -> io::Result<Command> {
        let launcher = Path::new(BWRAP);
        if !launcher.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "install bubblewrap at /usr/bin/bwrap to run separately installed connectors",
            ));
        }
        let mut command = super::command(launcher);
        command.args([
            "--unshare-user",
            "--disable-userns",
            "--unshare-pid",
            "--unshare-net",
            "--unshare-ipc",
            "--unshare-uts",
            "--new-session",
            "--die-with-parent",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--size",
            "268435456",
            "--tmpfs",
            SCRATCH,
            "--clearenv",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "LANG",
            "C.UTF-8",
            "--setenv",
            "HOME",
            SCRATCH,
            "--setenv",
            "TMPDIR",
            SCRATCH,
        ]);
        for path in [
            "/usr/bin",
            "/usr/lib",
            "/usr/lib64",
            "/usr/libexec",
            "/usr/share",
            "/bin",
            "/lib",
            "/lib64",
            "/etc/ld.so.cache",
        ] {
            command.args(["--ro-bind-try", path, path]);
        }
        for mount in &self.0 {
            if let Some(source) = &mount.source {
                command
                    .arg("--ro-bind")
                    .arg(&source.path)
                    .arg(&mount.destination);
            }
        }
        // A private working directory permits local scratch files without
        // changing the connector package or any approved history.
        command.args(["--remount-ro", "/", "--chdir", SCRATCH, "--"]);
        command.arg(program).args(args);
        Ok(command)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Mount {
    destination: PathBuf,
    source: Option<Source>,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    path: PathBuf,
    device: u64,
    inode: u64,
    #[cfg(target_os = "macos")]
    directory: bool,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Mount {
    fn resolve(destination: &Path) -> io::Result<Self> {
        check_path(destination)?;
        let source = match destination.canonicalize() {
            Ok(path) => {
                use std::os::unix::fs::MetadataExt;
                check_path(&path)?;
                let metadata = path.metadata()?;
                if !metadata.is_file() && !metadata.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "connector paths must be regular files or directories",
                    ));
                }
                Some(Source {
                    path,
                    device: metadata.dev(),
                    inode: metadata.ino(),
                    #[cfg(target_os = "macos")]
                    directory: metadata.is_dir(),
                })
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        Ok(Self {
            destination: destination.to_owned(),
            source,
        })
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn check_path(path: &Path) -> io::Result<()> {
    use std::path::Component;

    if !path.is_absolute()
        || !path
            .components()
            .any(|part| matches!(part, Component::Normal(_)))
        || path.components().any(|part| part == Component::ParentDir)
        || ["/dev", "/proc", "/run", "/sys"]
            .iter()
            .any(|parent| path.starts_with(parent))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "connector paths must be absolute and outside the system's device, process and runtime directories",
        ));
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

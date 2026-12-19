//! Launch a history connector with inherited platform limits and private pipes.
use std::{
    io,
    path::Path,
    process::{ExitStatus, Stdio},
};
use tokio::process::Command;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod group;
mod sandbox;
#[cfg(windows)]
mod windows;
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub use group::Child;
pub use sandbox::{Mounts, Sandbox, Scratch};
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub use tokio::process::Child;
#[cfg(windows)]
pub use windows::Child;

pub const PROTOCOL_VERSION: u16 = 1;

#[cfg(not(windows))]
pub type PipeInput = tokio::process::ChildStdin;
#[cfg(not(windows))]
pub type PipeOutput = tokio::process::ChildStdout;
#[cfg(windows)]
pub type PipeInput = Box<dyn tokio::io::AsyncWrite + Send + Sync + Unpin>;
#[cfg(windows)]
pub type PipeOutput = Box<dyn tokio::io::AsyncRead + Send + Sync + Unpin>;

pub struct Spawned {
    pub child: Child,
    pub input: PipeInput,
    pub output: PipeOutput,
}

pub fn spawn(command: Command) -> io::Result<Spawned> {
    #[cfg(windows)]
    let (child, input, output) = windows::spawn(command)?;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let (child, input, output) = group::spawn(command)?;
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let (child, input, output) = {
        let mut command = command;
        let mut child = command.spawn()?;
        let input = child.stdin.take();
        let output = child.stdout.take();
        (child, input, output)
    };
    with_pipes((child, input, output))
}

fn with_pipes(
    (child, input, output): (Child, Option<PipeInput>, Option<PipeOutput>),
) -> io::Result<Spawned> {
    let (Some(input), Some(output)) = (input, output) else {
        return Err(io::Error::other("connector process has no protocol pipes"));
    };
    Ok(Spawned {
        child,
        input,
        output,
    })
}

/// A connector receives configuration through its pipe. Supply only the
/// environment needed to locate its language runtime and local temporary files.
pub fn command(program: &Path) -> Command {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let mut command = limited_command(program, Limits::DEFAULT);
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let mut command = Command::new(program);
    command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for key in [
        "PATH",
        "LANG",
        "LC_ALL",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "TMPDIR",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
}

pub fn exit_reason(status: ExitStatus) -> String {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::process::ExitStatusExt;
        if status.signal() == Some(rustix::process::Signal::XCPU.as_raw()) {
            return "connector exceeded its CPU time limit".into();
        }
    }
    #[cfg(windows)]
    if status.code() == Some(windows_sys::Win32::Foundation::ERROR_NOT_ENOUGH_QUOTA.cast_signed()) {
        return "connector exceeded its CPU time limit".into();
    }
    format!("connector exited ({status})")
}

pub fn memory_limit_reason(child: &Child) -> Option<String> {
    #[cfg(target_os = "macos")]
    return child.memory_limit_reason();
    #[cfg(not(target_os = "macos"))]
    {
        let _ = child;
        None
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Clone, Copy)]
struct Limits {
    #[cfg(target_os = "linux")]
    address_kib: u64,
    cpu_soft_seconds: u64,
    cpu_hard_seconds: u64,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl Limits {
    const DEFAULT: Self = Self {
        #[cfg(target_os = "linux")]
        address_kib: 4 * 1024 * 1024,
        cpu_soft_seconds: 30 * 60,
        cpu_hard_seconds: 30 * 60 + 5,
    };
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn limited_command(program: &Path, limits: Limits) -> Command {
    // Install the limits before exec, including for programs loaded through a
    // shebang. Keep any stricter inherited limit. The only script is this
    // constant, and the executable and its arguments remain positional data.
    const LAUNCH: &str = r#"
set -e
lower_limit() {
    current=$(ulimit "$1" "$2")
    if [ "$current" = unlimited ] || [ "$current" -gt "$3" ]; then
        ulimit "$1" "$2" "$3"
    fi
}
if [ -n "$1" ]; then
    lower_limit -S -v "$1"
    lower_limit -H -v "$1"
fi
lower_limit -S -t "$2"
lower_limit -H -t "$3"
lower_limit -S -c 0
lower_limit -H -c 0
shift 3
exec "$@"
"#;
    let mut command = Command::new("/bin/sh");
    #[cfg(target_os = "linux")]
    let address_kib = limits.address_kib.to_string();
    #[cfg(target_os = "macos")]
    let address_kib = "";
    command
        .args(["-c", LAUNCH, "mash-connector"])
        .arg(address_kib)
        .arg(limits.cpu_soft_seconds.to_string())
        .arg(limits.cpu_hard_seconds.to_string())
        .arg(program);
    command
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests;

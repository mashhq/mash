//! Launch a history connector with inherited platform limits and private pipes.
use std::{
    io,
    path::Path,
    process::{ExitStatus, Stdio},
};
use tokio::process::{ChildStdin, ChildStdout, Command};

mod sandbox;
#[cfg(windows)]
mod windows;
pub use sandbox::{Mounts, Sandbox};
#[cfg(not(windows))]
pub use tokio::process::Child;
#[cfg(windows)]
pub use windows::Child;

pub const PROTOCOL_VERSION: u16 = 1;

pub struct Spawned {
    pub child: Child,
    pub input: ChildStdin,
    pub output: ChildStdout,
}

pub fn spawn(command: Command) -> io::Result<Spawned> {
    #[cfg(windows)]
    let (child, input, output) = windows::spawn(command)?;
    #[cfg(not(windows))]
    let (child, input, output) = {
        let mut command = command;
        let mut child = command.spawn()?;
        let input = child.stdin.take();
        let output = child.stdout.take();
        (child, input, output)
    };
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
    #[cfg(target_os = "linux")]
    let mut command = limited_command(program, Limits::DEFAULT);
    #[cfg(not(target_os = "linux"))]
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
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::ExitStatusExt;
        if status.signal() == Some(rustix::process::Signal::XCPU.as_raw()) {
            return "connector exceeded its CPU time limit".into();
        }
    }
    format!("connector exited ({status})")
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy)]
struct Limits {
    address_kib: u64,
    cpu_soft_seconds: u64,
    cpu_hard_seconds: u64,
}

#[cfg(target_os = "linux")]
impl Limits {
    const DEFAULT: Self = Self {
        address_kib: 4 * 1024 * 1024,
        cpu_soft_seconds: 30 * 60,
        cpu_hard_seconds: 30 * 60 + 5,
    };
}

#[cfg(target_os = "linux")]
fn limited_command(program: &Path, limits: Limits) -> Command {
    // Install both limits before exec, including for programs loaded through a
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
lower_limit -S -v "$1"
lower_limit -H -v "$1"
lower_limit -S -t "$2"
lower_limit -H -t "$3"
lower_limit -S -c 0
lower_limit -H -c 0
shift 3
exec "$@"
"#;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", LAUNCH, "mash-connector"])
        .arg(limits.address_kib.to_string())
        .arg(limits.cpu_soft_seconds.to_string())
        .arg(limits.cpu_hard_seconds.to_string())
        .arg(program);
    command
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

//! Processes that outlive the command that started them, and the signals
//! that stop them: what the owner of a service run without containers needs.
//! Unix only; Windows has neither sessions nor these signals.
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::process::Stdio;

/// The ways a process is asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// `SIGINT`: `PostgreSQL`'s fast shutdown, and the Mash server's stop.
    Interrupt,
    /// `SIGTERM`: the ordinary request to stop.
    Terminate,
    /// `SIGKILL`: for a process that ignored the request.
    Kill,
}

fn pid(process: u32) -> io::Result<rustix::process::Pid> {
    i32::try_from(process)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a process ID"))
}

/// Send `signal` to one process.
pub fn signal(process: u32, signal: Signal) -> io::Result<()> {
    let signal = match signal {
        Signal::Interrupt => rustix::process::Signal::INT,
        Signal::Terminate => rustix::process::Signal::TERM,
        Signal::Kill => rustix::process::Signal::KILL,
    };
    rustix::process::kill_process(pid(process)?, signal).map_err(io::Error::from)
}

/// Whether a process with this ID exists. One that belongs to another user
/// counts: it exists, though this user may not signal it.
pub fn alive(process: u32) -> bool {
    let Ok(pid) = pid(process) else {
        return false;
    };
    match rustix::process::test_kill_process(pid) {
        Ok(()) => true,
        Err(error) => error == rustix::io::Errno::PERM,
    }
}

/// Leave the session of whatever started this process, so closing its
/// terminal or interrupting it no longer reaches this one. A process that
/// already leads a session (one started by a service manager) is left as it is.
pub fn own_session() {
    let _ = rustix::process::setsid();
}

/// Start a program that keeps running after this process ends: no input,
/// its output appended to `log`. It should call [`own_session`] first thing.
/// Its exit status is collected if this process is still there for it.
pub fn spawn_detached(program: &Path, arguments: &[OsString], log: &Path) -> io::Result<u32> {
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    super::private_file(&mut options);
    let output = options.open(log)?;
    let mut child = std::process::Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output)
        .spawn()?;
    let process = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(process)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signal_stops_a_process_and_alive_says_so() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        assert!(alive(child.id()));
        signal(child.id(), Signal::Terminate).unwrap();
        let status = child.wait().unwrap();
        assert!(!status.success());
        assert!(!alive(child.id()));
        assert!(!alive(0));
        assert!(signal(u32::MAX, Signal::Kill).is_err());
    }

    #[test]
    fn a_detached_program_writes_to_its_log() {
        let root = tempfile::tempdir().unwrap();
        let log = root.path().join("out.log");
        spawn_detached(
            Path::new("sh"),
            &["-c".into(), "echo started; echo failed >&2".into()],
            &log,
        )
        .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .count()
            < 2
        {
            assert!(std::time::Instant::now() < deadline, "no output");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(
            text.contains("started") && text.contains("failed"),
            "{text}"
        );
    }
}

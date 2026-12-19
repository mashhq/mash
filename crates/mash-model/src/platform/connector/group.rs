use rustix::{
    io::Errno,
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use std::{io, process::ExitStatus};
use tokio::process::{Child as TokioChild, ChildStdin, ChildStdout, Command};
use tokio::signal::unix::{SignalKind, signal};

#[cfg(target_os = "macos")]
mod memory;

pub struct Child {
    inner: TokioChild,
    group: Option<Pid>,
    #[cfg(target_os = "macos")]
    memory: memory::Watch,
}

pub(super) fn spawn(
    command: Command,
) -> io::Result<(Child, Option<ChildStdin>, Option<ChildStdout>)> {
    spawn_group(
        command,
        #[cfg(target_os = "macos")]
        memory::BUDGET,
    )
}

fn spawn_group(
    mut command: Command,
    #[cfg(target_os = "macos")] budget: u64,
) -> io::Result<(Child, Option<ChildStdin>, Option<ChildStdout>)> {
    let mut inner = command.process_group(0).spawn()?;
    let group = inner
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(Pid::from_raw)
        .ok_or_else(|| io::Error::other("connector process has no valid PID"))?;
    let input = inner.stdin.take();
    let output = inner.stdout.take();
    Ok((
        Child {
            inner,
            group: Some(group),
            #[cfg(target_os = "macos")]
            memory: memory::Watch::start(group, budget),
        },
        input,
        output,
    ))
}

impl Child {
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn id(&self) -> Option<u32> {
        self.inner.id()
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if let Some(group) = self.group {
            #[cfg(target_os = "macos")]
            let mut monitor = self.memory.lock();
            match exited(group) {
                Ok(false) => return Ok(None),
                Ok(true) => {
                    // Kill descendants while the unreaped leader still reserves its PID.
                    match kill_group(group) {
                        Ok(()) => {}
                        // Darwin can return EPERM when the already-killed group
                        // contains only members that have exited or are exiting.
                        #[cfg(target_os = "macos")]
                        Err(Errno::PERM) if monitor.killed_for_memory() => {}
                        Err(error) => return Err(error.into()),
                    }
                }
                Err(Errno::CHILD) => {}
                Err(error) => return Err(error.into()),
            }
            #[cfg(target_os = "macos")]
            monitor.stop();
            self.group = None;
        }
        self.inner.try_wait()
    }

    #[cfg(target_os = "macos")]
    pub(super) fn memory_limit_reason(&self) -> Option<String> {
        self.memory.reason()
    }

    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        // Subscribe before checking the leader so an exit between the check
        // and the wait still wakes us without reaping the leader.
        let mut changed = signal(SignalKind::child())?;
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            if changed.recv().await.is_none() {
                return Err(io::Error::other("connector child signal stream closed"));
            }
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        #[cfg(target_os = "macos")]
        self.memory.lock().stop();
        if let Some(group) = self.group
            && exited(group).is_ok()
        {
            let _ = kill_group(group);
        }
    }
}

fn exited(pid: Pid) -> Result<bool, Errno> {
    loop {
        match waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
        ) {
            Err(Errno::INTR) => {}
            result => return result.map(|status| status.is_some()),
        }
    }
}

fn kill_group(group: Pid) -> Result<(), Errno> {
    match kill_process_group(group, Signal::KILL) {
        Ok(()) | Err(Errno::SRCH) => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, time::Duration};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
    use tokio::time::timeout;

    async fn start(role: &str) -> (Child, ChildStdin, BufReader<ChildStdout>) {
        let mut command = super::super::command(Path::new("/bin/sh"));
        command.args([
            "-c",
            r#"
/bin/sh -c 'printf "%s\n" descendant-ready; exec /bin/sleep 30' &
if [ "$1" = wait ]; then
    wait
else
    read -r line || true
fi
"#,
            "group-fixture",
            role,
        ]);
        let super::super::Spawned {
            child,
            input,
            output,
        } = super::super::spawn(command).unwrap();
        let mut output = BufReader::new(output);
        let mut line = String::new();
        timeout(Duration::from_secs(5), output.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(line, "descendant-ready\n");
        (child, input, output)
    }

    async fn assert_pipe_closed(mut output: BufReader<ChildStdout>) {
        let mut byte = [0];
        let read = timeout(Duration::from_secs(5), output.read(&mut byte))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(read, 0);
    }

    #[tokio::test]
    async fn dropping_the_connector_ends_its_process_group() {
        let (mut child, _input, output) = start("wait").await;
        assert!(child.try_wait().unwrap().is_none());
        drop(child);
        assert_pipe_closed(output).await;
    }

    #[tokio::test]
    async fn reaping_the_leader_ends_its_remaining_process_group() {
        let (mut child, input, output) = start("exit").await;
        assert!(child.try_wait().unwrap().is_none());
        let (status, ()) = tokio::join!(timeout(Duration::from_secs(5), child.wait()), async {
            tokio::task::yield_now().await;
            drop(input);
        });
        assert!(status.unwrap().unwrap().success());
        assert_pipe_closed(output).await;
    }
}

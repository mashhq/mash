use rustix::{
    io::Errno,
    process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid},
};
use std::{io, process::ExitStatus, time::Duration};
use tokio::process::{Child as TokioChild, ChildStdin, ChildStdout, Command};

pub struct Child {
    inner: TokioChild,
    group: Option<Pid>,
}

pub(super) fn spawn(
    mut command: Command,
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
        },
        input,
        output,
    ))
}

impl Child {
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        if let Some(group) = self.group {
            match exited(group) {
                Ok(false) => return Ok(None),
                Ok(true) => {
                    // Kill descendants while the unreaped leader still reserves its PID.
                    kill_group(group)?;
                }
                Err(Errno::CHILD) => {}
                Err(error) => return Err(error.into()),
            }
            self.group = None;
        }
        self.inner.try_wait()
    }

    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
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

fn kill_group(group: Pid) -> io::Result<()> {
    match kill_process_group(group, Signal::KILL) {
        Ok(()) | Err(Errno::SRCH) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
    use tokio::time::timeout;

    async fn start(role: &str) -> (Child, BufReader<ChildStdout>) {
        let mut command = super::super::command(Path::new("/bin/sh"));
        command.args([
            "-c",
            r#"
/bin/sh -c 'printf "%s\n" descendant-ready; exec /bin/sleep 30' &
if [ "$1" = wait ]; then wait; fi
"#,
            "group-fixture",
            role,
        ]);
        let (child, _, output) = spawn(command).unwrap();
        let mut output = BufReader::new(output.unwrap());
        let mut line = String::new();
        timeout(Duration::from_secs(5), output.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(line, "descendant-ready\n");
        (child, output)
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
        let (mut child, output) = start("wait").await;
        assert!(child.try_wait().unwrap().is_none());
        drop(child);
        assert_pipe_closed(output).await;
    }

    #[tokio::test]
    async fn reaping_the_leader_ends_its_remaining_process_group() {
        let (mut child, output) = start("exit").await;
        let status = timeout(Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(status.success());
        assert_pipe_closed(output).await;
    }
}

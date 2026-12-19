//! Own the Job Object for a connector and its descendants.
use process_wrap::tokio::{ChildWrapper, CommandWrap, JobObject, KillOnDrop};
use std::{io, process::ExitStatus, time::Duration};
use tokio::process::{ChildStdin, ChildStdout, Command};

pub struct Child(Box<dyn ChildWrapper>);

pub(super) fn spawn(
    command: Command,
) -> io::Result<(Child, Option<ChildStdin>, Option<ChildStdout>)> {
    let mut wrapped = CommandWrap::from(command);
    // The wrapper starts the process suspended, assigns it to the job, then resumes it.
    wrapped.wrap(KillOnDrop).wrap(JobObject);
    let mut child = wrapped.spawn()?;
    let input = child.stdin().take();
    let output = child.stdout().take();
    Ok((Child(child), input, output))
}

impl Child {
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.0.try_wait()
    }

    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        // Wait for the connector itself. The job still owns its descendants until
        // Child is dropped, even if a descendant outlives a graceful Stop.
        loop {
            if let Some(status) = self.try_wait()? {
                return Ok(status);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, process::Stdio, thread};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    const ROLE: &str = "MASH_CONNECTOR_JOB_TEST_ROLE";
    const FIXTURE: &str = "platform::connector::windows::tests::connector_job_fixture";
    const READY: &str = "connector job descendant ready";

    #[test]
    #[expect(
        clippy::zombie_processes,
        reason = "the early-exit fixture leaves its descendant in the job"
    )]
    fn connector_job_fixture() {
        match env::var(ROLE).as_deref() {
            Ok(role @ ("leader" | "early-exit")) => {
                let mut descendant = std::process::Command::new(env::current_exe().unwrap())
                    .args(["--exact", FIXTURE, "--nocapture"])
                    .env(ROLE, "descendant")
                    .stdout(Stdio::inherit())
                    .spawn()
                    .unwrap();
                if role == "leader" {
                    assert!(descendant.wait().unwrap().success());
                }
            }
            Ok("descendant") => {
                println!("{READY}");
                thread::sleep(Duration::from_secs(30));
            }
            _ => {}
        }
    }

    #[tokio::test]
    async fn dropping_the_connector_closes_pipes_held_by_its_descendants() {
        assert_descendant_stops("leader").await;
        assert_descendant_stops("early-exit").await;
    }

    async fn assert_descendant_stops(role: &str) {
        let mut command = super::super::command(&env::current_exe().unwrap());
        command
            .args(["--exact", FIXTURE, "--nocapture"])
            .env(ROLE, role);
        let super::super::Spawned {
            mut child,
            input,
            output,
        } = super::super::spawn(command).unwrap();
        let mut output = BufReader::new(output);
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(10), async {
            while output.read_line(&mut line).await.unwrap() != 0 {
                if line.contains(READY) {
                    return;
                }
                line.clear();
            }
            panic!("connector fixture exited before starting its descendant");
        })
        .await
        .unwrap();
        if role == "early-exit" {
            let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
                .await
                .expect("the leader can exit before the descendant")
                .unwrap();
            assert!(status.success());
        }
        drop(child);
        drop(input);
        tokio::time::timeout(Duration::from_secs(5), output.read_to_end(&mut Vec::new()))
            .await
            .expect("the descendant must release the pipe promptly")
            .unwrap();
    }
}

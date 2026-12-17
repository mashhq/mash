//! Register shutdown requests before admitting work; callers decide how to drain.
use std::io;

/// Interrupt and, on Unix, the service manager's ordinary termination request.
/// Construct this before starting work so the default SIGTERM action cannot
/// terminate an admitted operation while the listener task is being scheduled.
pub struct ShutdownSignal {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
}

impl ShutdownSignal {
    /// Install the platform handlers in the current Tokio runtime.
    pub fn new() -> io::Result<Self> {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            Ok(Self {
                interrupt: signal(SignalKind::interrupt())?,
                terminate: signal(SignalKind::terminate())?,
            })
        }
        #[cfg(not(unix))]
        Ok(Self {})
    }

    /// Wait for a stop request without cancelling any admitted application work.
    pub async fn receive(&mut self) -> io::Result<()> {
        #[cfg(unix)]
        {
            let received = tokio::select! {
                received = self.interrupt.recv() => received,
                received = self.terminate.recv() => received,
            };
            received.ok_or_else(|| io::Error::other("shutdown signal stream closed"))
        }
        #[cfg(not(unix))]
        tokio::signal::ctrl_c().await
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::platform::daemon::{self, Signal};
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    struct SignalChild(Child);
    impl Drop for SignalChild {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn wait_for(path: &Path, child: &mut Child) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !path.exists() {
            assert!(
                child.try_wait().unwrap().is_none(),
                "signal child exited early"
            );
            assert!(
                Instant::now() < deadline,
                "signal child did not reach barrier"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[tokio::test]
    async fn signal_child() {
        let Some(root) = std::env::var_os("MASH_TEST_SHUTDOWN_CHILD") else {
            return;
        };
        let root = std::path::PathBuf::from(root);
        let mut shutdown = ShutdownSignal::new().unwrap();
        std::fs::write(root.join("ready"), "ready").unwrap();
        shutdown.receive().await.unwrap();
        std::fs::write(root.join("requested"), "draining").unwrap();
        while !root.join("release").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        std::fs::write(root.join("completed"), "completed").unwrap();
    }

    #[test]
    fn interrupt_and_terminate_allow_the_caller_to_finish_admitted_work() {
        for signal in [Signal::Interrupt, Signal::Terminate] {
            let root = tempfile::tempdir().unwrap();
            let mut process = SignalChild(
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "platform::shutdown::tests::signal_child"])
                    .env("MASH_TEST_SHUTDOWN_CHILD", root.path())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .unwrap(),
            );
            let child = &mut process.0;
            wait_for(&root.path().join("ready"), child);
            daemon::signal(child.id(), signal).unwrap();
            wait_for(&root.path().join("requested"), child);
            assert!(child.try_wait().unwrap().is_none());
            assert!(!root.path().join("completed").exists());
            std::fs::write(root.path().join("release"), "finish").unwrap();
            wait_for(&root.path().join("completed"), child);
            assert!(child.wait().unwrap().success());
        }
    }
}

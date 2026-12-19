use libproc::{
    pid_rusage::{RUsageInfoV0, pidrusage},
    processes::{ProcFilter, pids_by_type},
};
use rustix::process::{Pid, getpgid};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::task::JoinHandle;

pub(super) const BUDGET: u64 = 4 * 1024 * 1024 * 1024;
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);

pub(super) struct Watch {
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

#[derive(Default)]
pub(super) struct State {
    stopped: bool,
    exceeded_bytes: Option<u64>,
}

impl State {
    pub(super) fn stop(&mut self) {
        self.stopped = true;
    }

    pub(super) fn killed_for_memory(&self) -> bool {
        self.exceeded_bytes.is_some()
    }
}

impl Watch {
    pub(super) fn start(group: Pid, budget: u64) -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let task_state = Arc::clone(&state);
        let task = tokio::spawn(async move {
            loop {
                tokio::time::sleep(SAMPLE_INTERVAL).await;
                if lock(&task_state).stopped {
                    return;
                }
                let Some(bytes) = footprint(group).filter(|bytes| *bytes > budget) else {
                    continue;
                };
                let mut state = lock(&task_state);
                // Reaping or dropping the child disarms the watcher under this
                // lock before its group leader's PID may be reused.
                if state.stopped || super::exited(group) != Ok(false) {
                    return;
                }
                if super::kill_group(group).is_ok() {
                    state.exceeded_bytes = Some(bytes);
                    return;
                }
            }
        });
        Self { state, task }
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub(super) fn reason(&self) -> Option<String> {
        self.lock()
            .exceeded_bytes
            .map(|bytes| format!("connector exceeded its memory budget (sampled {bytes} bytes)"))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn footprint(group: Pid) -> Option<u64> {
    let members = pids_by_type(ProcFilter::ByProgramGroup {
        pgrpid: u32::try_from(group.as_raw_pid()).ok()?,
    })
    .ok()?;
    // Processes can exit while the kernel snapshot is read. An unavailable
    // footprint contributes no evidence that the measured total is over budget.
    members
        .into_iter()
        .filter_map(|member| {
            let pid = Pid::from_raw(i32::try_from(member).ok()?)?;
            let usage = pidrusage::<RUsageInfoV0>(pid.as_raw_pid()).ok()?;
            (getpgid(Some(pid)).ok()? == group).then_some(usage.ri_phys_footprint)
        })
        .reduce(u64::saturating_add)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, hint::black_box, path::Path, thread};
    use tokio::io::AsyncReadExt as _;
    use tokio::time::timeout;

    const FIXTURE: &str = "platform::connector::group::memory::tests::allocate_in_child";
    const CHILD: &str = "MASH_CONNECTOR_MEMORY_FIXTURE";

    #[test]
    fn allocate_in_child() {
        if env::var_os(CHILD).is_some() {
            let memory = vec![1_u8; 64 * 1024 * 1024];
            black_box(&memory);
            println!("connector fixture allocated memory");
            thread::sleep(Duration::from_secs(30));
            black_box(memory);
        }
    }

    #[tokio::test]
    async fn a_connector_group_over_budget_is_terminated_and_reports_memory() {
        let mut command = super::super::super::command(Path::new("/bin/sh"));
        command
            .args([
                "-c",
                r#""$1" --exact "$2" --nocapture & wait"#,
                "memory-fixture",
            ])
            .arg(env::current_exe().unwrap())
            .arg(FIXTURE)
            .env(CHILD, "1");
        let (mut child, _input, output) =
            super::super::spawn_group(command, 32 * 1024 * 1024).unwrap();
        let status = timeout(Duration::from_secs(10), child.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(!status.success());
        assert!(
            child
                .memory_limit_reason()
                .unwrap()
                .starts_with("connector exceeded its memory budget")
        );
        // The allocating descendant inherits stdout. EOF confirms the
        // watchdog terminated more than the shell that led the group.
        let mut report = Vec::new();
        timeout(
            Duration::from_secs(3),
            output.unwrap().read_to_end(&mut report),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            String::from_utf8(report)
                .unwrap()
                .contains("connector fixture allocated memory")
        );
    }
}

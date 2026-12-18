//! Fail closed on unknown cgroup/RSS measurements; stop the whole test at4GiB.
use std::path::PathBuf;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

static START: OnceLock<Instant> = OnceLock::new();

fn backend_sampler() {
    let pid = std::env::var("MASH_TOPIC_BACKEND_SAMPLER_PID").unwrap();
    assert!(pid.parse::<u32>().is_ok(), "invalid backend sampler PID");
    let status = std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .expect("backend memory sampler exited; measurement unknown");
    let (_, state) = status.rsplit_once(')').unwrap();
    assert!(
        !state.trim_start().starts_with('Z'),
        "backend memory sampler exited; measurement unknown"
    );
}

fn cgroup() -> PathBuf {
    let membership = std::fs::read_to_string("/proc/self/cgroup").unwrap();
    let path = membership
        .lines()
        .find_map(|line| line.strip_prefix("0::"))
        .unwrap();
    assert!(
        path.contains("agent-test"),
        "trial must run through agent-test"
    );
    PathBuf::from(format!("/sys/fs/cgroup{path}"))
}

fn number(path: &std::path::Path) -> u64 {
    let value = std::fs::read_to_string(path)
        .unwrap()
        .trim()
        .parse::<u64>()
        .unwrap();
    assert!(value > 0, "unknown/zero memory measurement");
    value
}

pub(super) fn sample(stage: &str) {
    backend_sampler();
    let root = cgroup();
    let current = number(&root.join("memory.current"));
    let peak = number(&root.join("memory.peak"));
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let rss_kib = status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!(rss_kib > 0);
    let cpu = std::fs::read_to_string(root.join("cpu.stat")).unwrap();
    let io = std::fs::read_to_string("/proc/self/io").unwrap();
    let read = io
        .lines()
        .find_map(|line| line.strip_prefix("read_bytes: "))
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let written = io
        .lines()
        .find_map(|line| line.strip_prefix("write_bytes: "))
        .unwrap()
        .parse::<u64>()
        .unwrap();
    let usage = cpu
        .lines()
        .find_map(|line| line.strip_prefix("usage_usec "))
        .unwrap()
        .parse::<u64>()
        .unwrap();
    println!(
        "memory stage={stage} elapsed_ms={} cgroup_current={current} cgroup_peak={peak} cpu_usage_usec={usage} read_bytes={read} written_bytes={written} rss_bytes={}",
        START.get_or_init(Instant::now).elapsed().as_millis(),
        rss_kib * 1024
    );
    if current >= 4 * 1024 * 1024 * 1024 {
        eprintln!("calibration stopped: measured cgroup memory reached4GiB");
        std::process::exit(86);
    }
}

pub(super) struct Monitor {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Monitor {
    pub(super) fn start() -> Self {
        // Validate before starting background work; failure must not look like0.
        sample("monitor_start");
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let thread = std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| {
                let mut tick = 0;
                while !signal.load(Ordering::Relaxed) {
                    backend_sampler();
                    let current = number(&cgroup().join("memory.current"));
                    if current >= 4 * 1024 * 1024 * 1024 {
                        sample("memory_stop");
                    }
                    if tick % 10 == 0 {
                        sample("periodic");
                    }
                    tick += 1;
                    std::thread::sleep(Duration::from_millis(100));
                }
            });
            if result.is_err() {
                std::process::exit(87);
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }

    pub(super) fn finish(mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap();
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

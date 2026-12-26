use std::{io, sync::Arc, time::Duration};
use win_custody::{Job, JobLimits};

pub(super) const MEMORY_LIMIT: usize = 4 * 1024 * 1024 * 1024;
pub(super) const CPU_TIME_LIMIT: Duration = Duration::from_mins(30);

pub(super) fn create_job(bytes: usize, cpu_time: Duration) -> io::Result<Arc<Job>> {
    // Windows terminates every process in the job, with STATUS_QUOTA_EXCEEDED,
    // once they have used `cpu_time` of user-mode CPU time between them.
    let limits = JobLimits::new()
        .job_memory(bytes)
        .job_user_time(cpu_time)
        .kill_on_close(true);
    Ok(Arc::new(Job::create(&limits)?))
}

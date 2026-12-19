use std::{
    io,
    os::windows::io::{AsHandle as _, AsRawHandle as _},
    sync::Arc,
    time::Duration,
};
use win_custody::{Job, JobLimits};
use windows_sys::Win32::System::JobObjects::{
    JOB_OBJECT_LIMIT_JOB_MEMORY, JOB_OBJECT_LIMIT_JOB_TIME, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_LIMIT_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};

pub(super) const MEMORY_LIMIT: usize = 4 * 1024 * 1024 * 1024;
pub(super) const CPU_TIME_LIMIT: Duration = Duration::from_mins(30);

pub(super) fn create_job(bytes: usize, cpu_time: Duration) -> io::Result<Arc<Job>> {
    let ticks = i64::try_from(cpu_time.as_nanos().div_ceil(100))
        .ok()
        .filter(|ticks| *ticks > 0 && bytes > 0)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid connector job limits")
        })?;
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_JOB_MEMORY
                | JOB_OBJECT_LIMIT_JOB_TIME
                | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            PerJobUserTimeLimit: ticks,
            ..Default::default()
        },
        JobMemoryLimit: bytes,
        ..Default::default()
    };
    let job = Job::create(&JobLimits::new())?;
    let handle = job.as_handle();
    #[expect(
        unsafe_code,
        reason = "win-custody does not expose a job CPU-time limit"
    )]
    // SAFETY: the owned job keeps its borrowed handle live for the call. The pointer
    // and length describe the initialized structure required by the information class.
    let applied = unsafe {
        SetInformationJobObject(
            handle.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            u32::try_from(size_of_val(&limits))
                .expect("Win32 job limits structure fits in a DWORD"),
        )
    };
    if applied == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Arc::new(job))
}

use super::*;

#[tokio::test]
async fn bounded_process_output_rejects_excess_bytes() {
    assert_eq!(read(&b"abc"[..], 3).await.unwrap(), b"abc");
    assert!(
        read(&b"abcd"[..], 3)
            .await
            .unwrap_err()
            .error
            .message
            .contains("byte limit")
    );
}

#[cfg(unix)]
async fn shell(script: &str, timeout: Duration, max_output: u64) -> Result<Vec<u8>, AppError> {
    exchange(
        Path::new("/bin/sh"),
        &["-c".into(), script.into()],
        b"hello".to_vec(),
        timeout,
        max_output,
    )
    .await
}

#[cfg(unix)]
#[tokio::test]
async fn bounded_process_closes_input_and_checks_completion() {
    assert_eq!(
        shell("cat", Duration::from_secs(2), 5).await.unwrap(),
        b"hello"
    );
    assert!(
        shell("cat; exit 7", Duration::from_secs(2), 5)
            .await
            .unwrap_err()
            .error
            .message
            .contains("complete successfully")
    );
    assert!(
        shell("cat", Duration::from_secs(2), 4)
            .await
            .unwrap_err()
            .error
            .message
            .contains("byte limit")
    );
    assert!(
        shell("cat >&2; printf done", Duration::from_secs(2), 4)
            .await
            .is_ok()
    );
}

/// A child's diagnostics are no part of its answer: an embedding child that
/// inherits `MASH_TRACE=1` writes about half a megabyte of traces for a
/// month's chats, which once failed the whole run with "runtime process
/// output exceeded its byte limit".
#[cfg(unix)]
#[tokio::test]
async fn bounded_process_ignores_however_much_the_child_logs() {
    let output = shell(
        "head -c 1048576 /dev/zero >&2; cat",
        Duration::from_secs(5),
        5,
    )
    .await
    .unwrap();
    assert_eq!(output, b"hello");
}

#[cfg(unix)]
#[tokio::test]
async fn bounded_process_deadline_terminates_waiting_child() {
    let started = std::time::Instant::now();
    let error = shell("exec sleep 30", Duration::from_millis(25), 5)
        .await
        .unwrap_err();
    assert!(error.error.message.contains("time budget"));
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn bounded_process_cancellation_terminates_started_child() {
    let directory = tempfile::tempdir().unwrap();
    let pid_path = directory.path().join("child.pid");
    let path_argument = pid_path.clone();
    let task = tokio::spawn(async move {
        exchange(
            Path::new("/bin/sh"),
            &[
                "-c".into(),
                "echo $$ > \"$1\"; exec sleep 30".into(),
                "fixture".into(),
                path_argument.into_os_string(),
            ],
            Vec::new(),
            Duration::from_secs(30),
            10,
        )
        .await
    });
    let pid = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(value) = std::fs::read_to_string(&pid_path)
                && let Ok(pid) = value.trim().parse::<u32>()
            {
                break pid;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    tokio::time::timeout(Duration::from_secs(2), async {
        while Path::new(&format!("/proc/{pid}")).exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("cancelled exchange reaps its child");
}

#[cfg(unix)]
#[tokio::test]
async fn watched_process_hands_over_each_error_line_and_ticks_between() {
    let mut lines = Vec::new();
    let mut ticks = 0;
    let completed = watch(
        Path::new("/bin/sh"),
        &[
            "-c".into(),
            "echo one >&2; printf 'two\\377\\n' >&2; sleep 1.2; echo out; echo three >&2; exit 3"
                .into(),
        ],
        Path::new("/"),
        Duration::from_secs(10),
        |line| match line {
            Some(line) => lines.push(line.to_owned()),
            None => ticks += 1,
        },
    )
    .await
    .unwrap();
    assert!(!completed.success);
    assert_eq!(completed.output, b"out\n");
    assert_eq!(lines, ["one", "two\u{fffd}", "three"]);
    assert!(ticks >= 1, "{ticks}");
    let stopped = watch(
        Path::new("/bin/sh"),
        &["-c".into(), "sleep 30".into()],
        Path::new("/"),
        Duration::from_millis(100),
        |_| {},
    )
    .await;
    assert!(stopped.err().unwrap().error.message.contains("time budget"));
}

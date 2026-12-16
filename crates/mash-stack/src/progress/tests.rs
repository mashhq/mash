use super::*;

/// Captured from Docker Compose 5.5 on a first start, with made-up names.
const DOCKER: &str = include_str!("docker-first-start.jsonl");
/// Podman 5.4 running Docker Compose as its provider, restarting a stack.
const PODMAN: &str = include_str!("podman-restart.jsonl");
const FAILED: &str = include_str!("docker-failed-pull.jsonl");

/// What `sample` prints, one event a second.
fn shown(sample: &str, live: bool, success: bool) -> (String, Progress) {
    let mut out = Vec::new();
    let mut display = Display::new(&mut out, live);
    let mut seconds = 0;
    for line in sample.lines() {
        seconds += 1;
        display.event(Some(line), Duration::from_secs(seconds));
    }
    display.event(None, Duration::from_secs(seconds + 40));
    let progress = display.finish(success, Duration::from_secs(seconds + 41));
    (String::from_utf8(out).unwrap(), progress)
}

#[test]
fn progress_without_a_terminal_is_one_line_a_step() {
    let (text, progress) = shown(DOCKER, false, true);
    assert_eq!(
        text,
        "[2/4] Downloading images\n\
         [2/4] Downloaded 2 images, 150 MB (0:19)\n\
         [3/4] Started 2 containers (0:28)\n\
         [4/4] 2 containers ready (1:13)\n\
         The Mash service is ready. Starting it took 1 min 13 s.\n"
    );
    assert!(progress.failure().is_none());
    // The log keeps what happened, not each byte count.
    assert!(progress.log().contains("\"Pulled\""));
    assert!(!progress.log().contains("\"current\""));
}

#[test]
fn progress_at_a_terminal_rewrites_one_line_with_counts_and_the_time() {
    let (text, _) = shown(DOCKER, true, true);
    let lines: Vec<&str> = text.split("\r\x1b[2K").collect();
    for expected in [
        "[2/4] Downloading images: 0 of 2 ready  0:02",
        "[2/4] Downloading images: 0 of 2 ready, 70 MB received  0:06",
        "[2/4] Downloading images: 1 of 2 ready, 150 MB received  0:11",
        "[2/4] Downloaded 2 images, 150 MB (0:19)\n",
        "[3/4] Starting containers: 1 of 2 started  0:24",
        // A container the next one waits for shows while the rest are held.
        "[3/4] Starting containers: 1 of 2 started, 1 ready  0:26",
        "[3/4] Started 2 containers (0:28)\n",
        "[4/4] Waiting for health checks: 1 of 2 ready  0:28",
        // The clock moves while nothing else does.
        "[4/4] Waiting for health checks: 2 of 2 ready  1:12",
        "[4/4] 2 containers ready (1:13)\nThe Mash service is ready. Starting it took 1 min 13 s.\n",
    ] {
        assert!(lines.contains(&expected), "{expected}\n{lines:#?}");
    }
    // Every rewrite fits a terminal line, so it never wraps.
    let longest = lines
        .iter()
        .flat_map(|line| line.lines())
        .map(str::len)
        .max();
    assert!(longest.unwrap() < 80, "{lines:#?}");
}

#[test]
fn progress_reads_a_restart_through_podman() {
    let (text, progress) = shown(PODMAN, false, true);
    assert_eq!(
        text,
        "[2/4] Images already downloaded (0:03)\n\
         [3/4] Started 2 containers (0:11)\n\
         [4/4] 2 containers ready (0:54)\n\
         The Mash service is ready. Starting it took 54 s.\n"
    );
    // What is not an event is kept for the log.
    assert!(progress.log().contains("external compose provider"));
}

#[test]
fn progress_keeps_what_compose_said_when_a_start_fails() {
    let (text, progress) = shown(FAILED, true, false);
    // The step it stopped at stays on screen.
    assert!(
        text.ends_with("[2/4] Downloading images: 0 of 1 ready  0:43\n"),
        "{text:?}"
    );
    assert_eq!(
        progress.failure().unwrap(),
        "Error response from daemon: failed to resolve reference \"example.test/mash-server:9.9\": not found"
    );
    assert_eq!(progress.log().lines().count(), 3);
    // A Compose that ends without an event still says which part failed.
    let mut partial = Progress::default();
    partial.read(FAILED.lines().nth(1).unwrap());
    assert_eq!(
        partial.failure().unwrap(),
        "Image example.test/mash-server:9.9: failed to resolve reference \"example.test/mash-server:9.9\": not found"
    );
}

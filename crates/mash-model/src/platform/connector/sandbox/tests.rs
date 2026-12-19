use super::*;
use std::{fs, net::TcpListener, os::unix::fs::symlink, time::Duration};
use tokio::io::{AsyncBufReadExt, BufReader};

#[tokio::test]
async fn the_connector_can_read_only_its_mounts_and_cannot_reach_the_host_network() {
    let fixture = tempfile::tempdir().unwrap();
    let package = fixture.path().join("package");
    let history = fixture.path().join("history");
    let runtime = fixture.path().join("runtime");
    for path in [&package, &history, &runtime] {
        fs::create_dir(path).unwrap();
        fs::write(path.join("visible"), "fixture").unwrap();
    }
    let private = fixture.path().join("unapproved");
    fs::write(&private, "private fixture").unwrap();
    symlink(&private, history.join("alias")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let host_namespace = fs::read_link("/proc/self/ns/net").unwrap();

    let script = r#"
import os
from pathlib import Path
import socket
import sys
import tempfile

package, history, runtime, forbidden, namespace, port = sys.argv[1:]
for directory in [package, history, runtime]:
    path = Path(directory) / "visible"
    assert path.read_text() == "fixture"
    try:
        path.write_text("changed")
    except OSError:
        pass
    else:
        raise AssertionError("read-only mount accepted a write")

assert not Path(forbidden).exists()
assert not (Path(history) / "alias").exists()
assert not (Path("/proc/1/root") / forbidden.lstrip("/")).exists()
with tempfile.TemporaryFile() as scratch:
    scratch.write(b"temporary")
cache = Path(os.environ["TMPDIR"]) / "parse-cache"
cache.mkdir()
(cache / "fixture").write_text("private parse state")
assert os.readlink("/proc/self/ns/net") != namespace
with socket.socket() as connection:
    connection.settimeout(1)
    try:
        connection.connect(("127.0.0.1", int(port)))
    except OSError:
        pass
    else:
        raise AssertionError("sandbox reached a listener on the host")
"#;
    let mounts = Sandbox::new("fixture", package.clone(), vec![runtime.clone()])
        .mounts(std::slice::from_ref(&history))
        .unwrap();
    let host_cache = fixture.path().join("reader-cache");
    let arguments = [
        OsString::from("-c"),
        OsString::from(script),
        package.into_os_string(),
        history.into_os_string(),
        runtime.into_os_string(),
        private.into_os_string(),
        host_namespace.into_os_string(),
        OsString::from(port.to_string()),
    ];
    let (mut command, scratch) = mounts
        .command(Path::new("/usr/bin/python3"), &arguments)
        .unwrap();
    assert_eq!(
        scratch.parse_cache_directory(host_cache.clone()),
        Path::new(SCRATCH).join("parse-cache")
    );
    let output = command
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!host_cache.exists());
}

#[test]
fn an_appearing_or_replaced_root_needs_a_new_mount() {
    let fixture = tempfile::tempdir().unwrap();
    let sandbox = Sandbox::new("fixture", fixture.path().join("package"), Vec::new());
    let file = fixture.path().join("history.jsonl");
    let roots = std::slice::from_ref(&file);
    let absent = sandbox.mounts(roots).unwrap();
    fs::write(&file, "first").unwrap();
    let original = sandbox.mounts(roots).unwrap();
    assert_ne!(absent, original);

    let newer = fixture.path().join("new.jsonl");
    fs::write(&newer, "second").unwrap();
    fs::rename(newer, &file).unwrap();
    assert_ne!(sandbox.mounts(roots).unwrap(), original);
}

#[tokio::test]
async fn dropping_a_sandboxed_connector_stops_its_descendants() {
    let package = tempfile::tempdir().unwrap();
    let mounts = Sandbox::new("fixture", package.path().to_owned(), Vec::new())
        .mounts(&[])
        .unwrap();
    let arguments = [
        OsString::from("-c"),
        OsString::from("sleep 120 & printf 'ready\\n'; wait"),
    ];
    let (command, _scratch) = mounts.command(Path::new("/bin/sh"), &arguments).unwrap();
    let super::super::Spawned { child, output, .. } = super::super::spawn(command).unwrap();
    let mut stdout = BufReader::new(output);
    let mut ready = String::new();
    tokio::time::timeout(Duration::from_secs(5), stdout.read_line(&mut ready))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ready, "ready\n");
    let descendants = process_descendants(child.id().unwrap());
    assert!(
        descendants.len() >= 2,
        "expected the shell and its sleep child"
    );
    drop(child);
    tokio::task::spawn_blocking(move || {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};

        for process in &descendants {
            let mut fd = [PollFd::new(process, PollFlags::IN)];
            let limit = Timespec {
                tv_sec: 5,
                tv_nsec: 0,
            };
            assert_ne!(
                poll(&mut fd, Some(&limit)).unwrap(),
                0,
                "connector descendant is still running"
            );
            assert!(fd[0].revents().intersects(PollFlags::IN | PollFlags::HUP));
        }
    })
    .await
    .unwrap();
}

fn process_descendants(pid: u32) -> Vec<std::os::fd::OwnedFd> {
    use rustix::process::{Pid, PidfdFlags, pidfd_open};

    fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
        .unwrap()
        .split_whitespace()
        .flat_map(|child| {
            let child: u32 = child.parse().unwrap();
            let pid = Pid::from_raw(i32::try_from(child).unwrap()).unwrap();
            let descriptor = pidfd_open(pid, PidfdFlags::empty()).unwrap();
            std::iter::once(descriptor).chain(process_descendants(child))
        })
        .collect()
}

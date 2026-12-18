//! The CLI must let its usage writer finish a short SQLite lock wait.
use std::io::{BufRead, BufReader};
use std::process::Stdio;
use std::time::Duration;

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn command_exit_drains_usage_after_a_short_write_lock() {
    locked_writer(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_command_exit_drains_usage_schema_and_row_after_a_short_write_lock() {
    locked_writer(false).await;
}

async fn locked_writer(initialized: bool) {
    let fixture = super::super::service::Fixture::new().await;
    let home = fixture.path();
    let config = home.join("node.toml");
    if initialized {
        let enabled = mash(home, &["--config", config.to_str().unwrap(), "usage", "on"]);
        assert!(enabled.status.success(), "{enabled:?}");
    }
    let lock = Connection::open(home.join("usage.sqlite3")).unwrap();
    // WAL permits the command's reads while this parent holds the write lock.
    // On first use, schema creation also has to wait for this lock.
    lock.pragma_update(None, "journal_mode", "WAL").unwrap();
    lock.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut command = fixture.process(&["list-chats"]);
    command
        .env_remove("MASH_USAGE")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    assert!(stdout.read_line(&mut line).unwrap() > 0);
    let answer: Value = serde_json::from_str(&line).expect("command flushed its JSON answer");
    assert!(answer.is_object(), "{answer}");

    // Start the hold after observing the real answer, rather than assuming
    // how long startup or the service request takes. This exceeds the old
    // one-second shutdown drain, but remains below SQLite's two-second wait.
    std::thread::sleep(Duration::from_millis(1200));
    let exited = child.try_wait().unwrap();
    lock.execute_batch("ROLLBACK").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        exited.is_none(),
        "CLI exited before the usage write could complete: {output:?}; answer={answer}"
    );
    assert!(output.status.success(), "{output:?}; answer={answer}");
    assert_eq!(
        calls(home).len(),
        1,
        "usage schema and row must be durable at child exit: {output:?}"
    );
    fixture.cleanup().await;
}

use mash_ingest::connector::{self, Event, ReadOutcome, Request};
use mash_model::platform::durable;
use same_file::Handle;
use std::{
    fs,
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

#[test]
fn append_resume_survives_restart_and_rechecks_the_retained_prefix() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let transcript = root.join("session.jsonl");
    let cache = root.join("state");
    let original = row("first", None, "original prompt");
    let added = row("second", Some("first"), "later reply");
    fs::write(&transcript, &original).unwrap();
    assert_eq!(read(&transcript, &cache, true), ["original prompt"]);

    let state = cache.join("claude-code");
    let log = fs::read_dir(&state)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| {
            path.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("parse-log-")
        })
        .unwrap();
    let original_log = Handle::from_path(&log).unwrap();
    let original_size = fs::metadata(&log).unwrap().len();

    fs::write(&transcript, format!("{original}{added}")).unwrap();
    let held = durable::lock(&state.join("writer.lock")).unwrap().unwrap();
    assert_eq!(
        read(&transcript, &cache, false),
        ["original prompt", "later reply"]
    );
    assert_eq!(fs::metadata(&log).unwrap().len(), original_size);
    drop(held);

    assert_eq!(
        read(&transcript, &cache, true),
        ["original prompt", "later reply"]
    );
    assert_eq!(Handle::from_path(&log).unwrap(), original_log);
    assert!(fs::metadata(&log).unwrap().len() > original_size);
    // Holding the old log open can prevent atomic replacement on Windows.
    drop(original_log);

    let edited = row("first", None, "modified prompt");
    assert_eq!(edited.len(), original.len());
    fs::write(&transcript, format!("{edited}{added}")).unwrap();
    assert_eq!(
        read(&transcript, &cache, true),
        ["modified prompt", "later reply"]
    );
    let updated = fs::read(&log).unwrap();
    assert!(
        updated
            .windows(b"modified prompt".len())
            .any(|part| part == b"modified prompt")
    );
    assert!(
        !updated
            .windows(b"original prompt".len())
            .any(|part| part == b"original prompt")
    );
}

fn row(id: &str, parent: Option<&str>, content: &str) -> String {
    let object = serde_json::json!({
        "type": "user", "sessionId": "session", "uuid": id, "parentUuid": parent,
        "message": { "role": "user", "content": content },
    });
    format!("{object}\n")
}

fn read(transcript: &Path, cache: &Path, enabled: bool) -> Vec<String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_mash-agent-connector"))
        .arg("claude-code")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let mut buffer = Vec::new();
    let mut send = |request| {
        connector::send(&mut input, &mut buffer, &request).unwrap();
        input.flush().unwrap();
    };
    send(Request::Hello {
        version: connector::VERSION,
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Hello {
            parse_cache: true,
            ..
        })
    ));
    send(Request::Configure {
        roots: vec![transcript.to_owned()],
        authoritative: true,
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Configured {})
    ));
    send(Request::SetParseCache {
        directory: cache.to_owned(),
    });
    assert!(matches!(connector::receive(&mut output).unwrap(),
        Some(Event::ParseCacheConfigured { enabled: active }) if active == enabled));
    send(Request::Scan {
        request_id: 1,
        sessions: None,
    });
    let Some(Event::Source {
        request_id: 1,
        source,
    }) = connector::receive(&mut output).unwrap()
    else {
        panic!("expected a source")
    };
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::ScanFinished {
            request_id: 1,
            complete: true
        })
    ));
    send(Request::Read {
        request_id: 2,
        source,
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Chat { request_id: 2, .. })
    ));
    let mut messages = Vec::new();
    loop {
        match connector::receive(&mut output).unwrap() {
            Some(Event::Messages {
                request_id: 2,
                rows,
            }) => messages.extend(rows.into_iter().map(|row| row.content)),
            Some(Event::ReadFinished {
                request_id: 2,
                outcome: ReadOutcome::Complete,
                ..
            }) => break,
            other => panic!("expected a complete snapshot, got {other:?}"),
        }
    }
    send(Request::Stop {});
    assert!(child.wait().unwrap().success());
    messages
}

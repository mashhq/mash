use mash_ingest::connector::{self, Event, Failure, PendingRead, ReadOutcome, Request};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

#[path = "connector_process/cache.rs"]
mod cache;
#[path = "connector_process/inbox.rs"]
mod inbox;

#[test]
fn the_reader_signals_a_change_in_its_configured_history() {
    let root = tempfile::tempdir().unwrap();
    let history = root.path().canonicalize().unwrap().join("history");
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
            version: connector::VERSION,
            watch: true,
            ..
        })
    ));
    send(Request::Configure {
        roots: vec![history.clone()],
        authoritative: false,
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Configured {})
    ));
    send(Request::Watch { enabled: true });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Watching {})
    ));

    // The configured root may first appear after the subscription. The
    // worker must attach to it before the next change inside the root.
    fs::create_dir(&history).unwrap();
    send(Request::WaitForChange {});
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Change { changed: true })
    ));
    fs::write(history.join("session.jsonl"), b"{}\n").unwrap();
    send(Request::WaitForChange {});
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Change { changed: true })
    ));
    send(Request::Stop {});
    assert!(child.wait().unwrap().success());
}

#[test]
fn one_reader_pushes_changes_while_serving_scans() {
    let root = tempfile::tempdir().unwrap();
    let history = root.path().canonicalize().unwrap().join("history");
    fs::create_dir(&history).unwrap();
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
            watch_push: true,
            read_current: true,
            ..
        })
    ));
    send(Request::Configure {
        roots: vec![history.clone()],
        authoritative: true,
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Configured {})
    ));
    send(Request::WatchPush {});
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Watching {})
    ));
    send(Request::Scan {
        request_id: 1,
        sessions: None,
    });
    assert!(pushed_scan(&mut output, 1).is_none());
    fs::write(
        history.join("session.jsonl"),
        b"{\"type\":\"user\",\"sessionId\":\"session\",\"uuid\":\"one\",\"message\":{\"role\":\"user\",\"content\":\"new prompt\"}}\n",
    )
    .unwrap();
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Changed {})
    ));
    send(Request::Scan {
        request_id: 2,
        sessions: None,
    });
    let source = pushed_scan(&mut output, 2).unwrap();
    let mut growing = fs::OpenOptions::new()
        .append(true)
        .open(history.join("session.jsonl"))
        .unwrap();
    writeln!(growing, "{{\"type\":\"user\",\"sessionId\":\"session\",\"uuid\":\"two\",\"parentUuid\":\"one\",\"message\":{{\"role\":\"user\",\"content\":\"second prompt\"}}}}").unwrap();
    drop(growing);
    send(Request::ReadCurrent {
        reads: vec![PendingRead {
            request_id: 3,
            source: source.clone(),
        }],
    });
    assert_eq!(pushed_read(&mut output, &source), 2);
    send(Request::Stop {});
    assert!(child.wait().unwrap().success());
}

fn pushed_read(output: &mut impl std::io::Read, source: &connector::Source) -> usize {
    let mut rows = 0;
    loop {
        match connector::receive(output).unwrap() {
            Some(Event::Changed {} | Event::Chat { request_id: 3, .. }) => {}
            Some(Event::Messages {
                request_id: 3,
                rows: batch,
            }) => rows += batch.len(),
            Some(Event::ReadFinished {
                request_id: 3,
                outcome: ReadOutcome::Complete,
                source: current,
                ..
            }) => {
                assert_eq!(current.key, source.key);
                assert!(current.size_bytes > source.size_bytes);
                return rows;
            }
            event => panic!("unexpected event {event:?}"),
        }
    }
}

fn pushed_scan(output: &mut impl std::io::Read, id: u64) -> Option<connector::Source> {
    let mut observed = None;
    loop {
        match connector::receive(output).unwrap() {
            Some(Event::Changed {}) => {}
            Some(Event::Source { request_id, source }) if request_id == id => {
                assert!(observed.replace(source).is_none());
            }
            Some(Event::ScanFinished {
                request_id,
                complete: true,
            }) if request_id == id => {
                return observed;
            }
            event => panic!("unexpected event {event:?}"),
        }
    }
}

#[test]
fn the_separate_reader_preserves_chat_ids_and_rejects_an_outdated_observation() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/claude-native-tools-2.1.296.jsonl");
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
    send(Request::Configure {
        roots: vec![fixture.clone()],
        authoritative: true,
    });
    send(Request::Scan {
        request_id: 1,
        sessions: Some(["claude-native-tools-2.1.296".to_owned()].into()),
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Hello {
            version: connector::VERSION,
            ..
        })
    ));
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Configured {})
    ));
    let Some(Event::Source {
        request_id: 1,
        source,
    }) = connector::receive(&mut output).unwrap()
    else {
        panic!("expected a source");
    };
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::ScanFinished {
            request_id: 1,
            complete: true
        })
    ));

    let mut stale = source.clone();
    stale.revision.push('0');
    send(Request::Read {
        request_id: 2,
        source: stale,
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Failed {
            request_id: Some(2),
            reason: Failure::SourceChanged
        })
    ));

    send(Request::Read {
        request_id: 3,
        source: source.clone(),
    });
    assert_matches_native_output(&mut output, &fixture, &source);

    send(Request::Scan {
        request_id: 4,
        sessions: Some(["another-session".to_owned()].into()),
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::ScanFinished {
            request_id: 4,
            complete: true
        })
    ));
    send(Request::Stop {});
    assert!(child.wait().unwrap().success());
}

fn assert_matches_native_output(
    output: &mut impl std::io::Read,
    fixture: &std::path::Path,
    source: &connector::Source,
) {
    let Some(Event::Chat {
        request_id: 3,
        chat,
    }) = connector::receive(output).unwrap()
    else {
        panic!("expected chat metadata");
    };
    let native = mash_ingest::parsers::parse_claude(fixture)
        .unwrap()
        .chat
        .unwrap();
    assert_eq!(native.id, chat.id);
    let mut messages = Vec::new();
    loop {
        match connector::receive(output).unwrap() {
            Some(Event::Messages {
                request_id: 3,
                rows,
            }) => messages.extend(rows),
            Some(Event::ReadFinished {
                request_id: 3,
                source: observed,
                outcome: ReadOutcome::Complete,
                ..
            }) => {
                assert_eq!(&observed, source);
                break;
            }
            other => panic!("expected a message or the final receipt, got {other:?}"),
        }
    }
    let expected: Vec<_> = native
        .messages
        .into_rows()
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(messages, expected);
}

#[test]
fn a_stale_read_in_a_batch_does_not_interrupt_the_next_snapshot() {
    let root = tempfile::tempdir().unwrap();
    let history = root.path().canonicalize().unwrap();
    for session in ["first", "second"] {
        let row = serde_json::json!({
            "type": "user", "sessionId": session, "uuid": session,
            "message": {"role": "user", "content": session},
        });
        fs::write(history.join(format!("{session}.jsonl")), format!("{row}\n")).unwrap();
    }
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
    send(Request::Configure {
        roots: vec![history],
        authoritative: true,
    });
    send(Request::Scan {
        request_id: 1,
        sessions: None,
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Hello {
            read_batch: true,
            ..
        })
    ));
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Configured {})
    ));
    let mut sources = Vec::new();
    while let Some(Event::Source {
        request_id: 1,
        source,
    }) = connector::receive(&mut output).unwrap()
    {
        sources.push(source);
    }
    let [mut stale, valid] = <[_; 2]>::try_from(sources).unwrap();
    stale.revision.push('0');
    send(Request::ReadBatch {
        reads: vec![
            PendingRead {
                request_id: 2,
                source: stale,
            },
            PendingRead {
                request_id: 3,
                source: valid.clone(),
            },
        ],
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Failed {
            request_id: Some(2),
            reason: Failure::SourceChanged
        })
    ));
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Chat { request_id: 3, .. })
    ));
    assert!(
        matches!(connector::receive(&mut output).unwrap(), Some(Event::Messages { request_id: 3, rows }) if rows.len() == 1)
    );
    assert!(matches!(connector::receive(&mut output).unwrap(),
        Some(Event::ReadFinished { request_id: 3, source, outcome: ReadOutcome::Complete, .. }) if source == valid));
    send(Request::Stop {});
    assert!(child.wait().unwrap().success());
}

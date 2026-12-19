use super::*;
use mash_ingest::{SourceIdentity, ingestion::Source};
use mash_model::provider::Provider;
use std::{collections::BTreeMap, io::Read, path::Path};

const SNAPSHOT: &[u8] = include_bytes!("../../../../connector-sdk/tests/fixtures/snapshot.json");
const APPEND: &[u8] = include_bytes!("../../../../connector-sdk/tests/fixtures/append.jsonl");

#[test]
fn legacy_reader_preserves_source_and_message_identities_and_skips_retired_exporters() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let active = root.join("reference");
    let retired = root.join("moved");
    fs::create_dir(&active).unwrap();
    fs::create_dir(&retired).unwrap();
    let snapshot = active.join("snapshot.json");
    let append = active.join("append.jsonl");
    let malformed = active.join("broken.json");
    fs::write(&snapshot, SNAPSHOT).unwrap();
    fs::write(&append, APPEND).unwrap();
    fs::write(&malformed, b"{").unwrap();
    fs::write(retired.join("retired.json"), b"{").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_mash-agent-connector"))
        .arg("legacy-inbox")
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
    send(Request::ConfigureInbox {
        roots: vec![root],
        authoritative: true,
        retired_exporters: std::collections::BTreeSet::from(["moved".to_owned()]),
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Configured {})
    ));
    send(Request::Scan {
        request_id: 1,
        sessions: None,
    });
    let mut sources = read_inbox_scan(&mut output);
    assert_eq!(sources.len(), 3);

    for (index, path) in [malformed.clone(), snapshot, append]
        .into_iter()
        .enumerate()
    {
        let request_id = index as u64 + 2;
        let key = Source::from_native(Provider::Custom, &SourceIdentity::file(&path)).key;
        let source = sources.remove(&key).unwrap();
        send(Request::Read {
            request_id,
            source: source.clone(),
        });
        if path == malformed {
            assert!(matches!(
                connector::receive(&mut output).unwrap(),
                Some(Event::InboxReadProblem { request_id: id, reason })
                    if id == request_id && reason.contains("invalid inbox snapshot")
            ));
            assert!(matches!(
                connector::receive(&mut output).unwrap(),
                Some(Event::ReadFinished {
                    request_id: id,
                    outcome: ReadOutcome::Incomplete,
                    first_record_issue: Some(issue),
                    ..
                }) if id == request_id && issue.source == malformed
            ));
            continue;
        }
        assert_legacy_snapshot(&mut output, &path, request_id, &source);
    }
    assert_legacy_change(&mut output, &mut send, &active);
    send(Request::Stop {});
    assert!(child.wait().unwrap().success());
}

fn read_inbox_scan(output: &mut impl Read) -> BTreeMap<String, connector::Source> {
    let mut sources = BTreeMap::new();
    loop {
        match connector::receive(output).unwrap().unwrap() {
            Event::InboxSource {
                request_id: 1,
                source,
                file,
            } => {
                assert_eq!(file.exporter, "reference");
                sources.insert(source.key.clone(), source);
            }
            Event::ScanFinished {
                request_id: 1,
                complete: true,
            } => return sources,
            event => panic!("unexpected inbox scan event: {event:?}"),
        }
    }
}

fn assert_legacy_change(output: &mut impl Read, send: &mut impl FnMut(Request), exporter: &Path) {
    send(Request::WatchPush {});
    assert!(matches!(
        connector::receive(output).unwrap(),
        Some(Event::Watching {})
    ));
    fs::write(exporter.join("new.json"), SNAPSHOT).unwrap();
    assert!(matches!(
        connector::receive(output).unwrap(),
        Some(Event::Changed {})
    ));
}

fn assert_legacy_snapshot(
    output: &mut impl Read,
    path: &Path,
    request_id: u64,
    source: &connector::Source,
) {
    let parsed = mash_ingest::inbox::parse(path).unwrap().chat.unwrap();
    assert!(matches!(
        connector::receive(output).unwrap(),
        Some(Event::Chat { request_id: id, chat }) if id == request_id && chat.id == parsed.id
    ));
    let Some(Event::Messages {
        request_id: id,
        rows,
    }) = connector::receive(output).unwrap()
    else {
        panic!("expected inbox messages");
    };
    assert_eq!(id, request_id);
    assert_eq!(
        rows.into_iter().map(|row| row.id).collect::<Vec<_>>(),
        parsed
            .messages
            .rows()
            .unwrap()
            .map(|row| row.unwrap().into_owned().id)
            .collect::<Vec<_>>()
    );
    assert!(matches!(
        connector::receive(output).unwrap(),
        Some(Event::ReadFinished {
            request_id: id, source: end, outcome: ReadOutcome::Complete, ..
            }) if id == request_id && &end == source
    ));
}

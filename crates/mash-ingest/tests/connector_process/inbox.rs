use super::*;
use mash_ingest::{SourceIdentity, ingestion::Source};
use mash_model::provider::Provider;
use std::{collections::BTreeMap, io::Read, path::Path};

const SNAPSHOT: &[u8] = include_bytes!("../../../../exporter/tests/fixtures/snapshot.json");
const APPEND: &[u8] = include_bytes!("../../../../exporter/tests/fixtures/append.jsonl");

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
        .args(["legacy-inbox", "moved"])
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
        roots: vec![root],
        authoritative: true,
    });
    assert!(matches!(
        connector::receive(&mut output).unwrap(),
        Some(Event::Configured {})
    ));
    send(Request::Scan {
        request_id: 1,
        sessions: None,
    });
    let mut sources = BTreeMap::new();
    loop {
        match connector::receive(&mut output).unwrap().unwrap() {
            Event::Source {
                request_id: 1,
                source,
            } => {
                sources.insert(source.key.clone(), source);
            }
            Event::ScanFinished {
                request_id: 1,
                complete: true,
            } => break,
            event => panic!("unexpected inbox scan event: {event:?}"),
        }
    }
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
    send(Request::Stop {});
    assert!(child.wait().unwrap().success());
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

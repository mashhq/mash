use super::*;
use crate::delivery::scan::{Policy, run_scan, tests::recording_service};

#[tokio::test]
async fn a_crash_mid_snapshot_leaves_its_checkpoint_and_other_connectors_continue() {
    let root = tempfile::tempdir().unwrap();
    let native = root.path().join("native");
    let reference = root.path().join("custom");
    fs::create_dir(&native).unwrap();
    fs::create_dir(&reference).unwrap();
    launcher(&native, "claude-code");
    package(&reference);
    native_frames(&native, &[("saved", 1), ("interrupted", 1)], false);
    let expected = kill_after_first_reply(&native);

    let (config, _) = recording_service(Some(mash_model::service_protocol::PROTOCOL), false).await;
    let options = IndexOptions {
        providers: [(Provider::ClaudeCode, vec![native.clone()])].into(),
        roots_are_authoritative: true,
        since_days: None,
        reach: Reach::Everything,
    };
    let policy = Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 2,
    };
    let connectors = [(
        "reference".into(),
        crate::config::ConfiguredConnector {
            package: reference.clone(),
            roots: vec![reference],
            runtime_paths: Vec::new(),
            legacy_inbox: None,
            signed: None,
        },
    )]
    .into();
    let directory = root.path().join("queue");
    let bundled = Catalog::from_readers(manifest::load(&native).unwrap());
    let first = run_scan(
        &config,
        &directory,
        options.clone(),
        policy.clone(),
        Packages {
            configured: Some(&connectors),
            include_custom: true,
            ..Packages::default()
        },
        &bundled,
        false,
    )
    .await
    .unwrap();
    assert_eq!(first.uploaded_sources, 2);
    assert_eq!(first.incomplete_scans, 1);
    assert_eq!(first.connector_failures[0].connector, "claude-code");
    assert_eq!(fs::read(native.join("requests")).unwrap(), expected);
    let failed = report::inspect(&directory, "claude-code").unwrap().unwrap();
    let report::Scan::Failed { reason } = failed.scan else {
        panic!("a connector killed midway through a read must report a failure");
    };
    assert!(reason.contains("SIGKILL"), "{reason}");
    assert!(failed.last_read_at.is_some());
    let healthy = report::inspect(&directory, "reference").unwrap().unwrap();
    assert!(matches!(healthy.scan, report::Scan::Complete));

    recovering_reader(&native);
    let second = run_scan(
        &config,
        &directory,
        options,
        policy,
        Packages {
            configured: Some(&connectors),
            include_custom: true,
            ..Packages::default()
        },
        &bundled,
        false,
    )
    .await
    .unwrap();
    assert_eq!((second.uploaded_sources, second.unchanged_sources), (1, 2));
    assert_eq!(second.incomplete_scans, 0);
    assert!(second.connector_failures.is_empty());
    let resumed = report::inspect(&directory, "claude-code").unwrap().unwrap();
    assert!(matches!(resumed.scan, report::Scan::Complete));
    let unchanged = report::inspect(&directory, "reference").unwrap().unwrap();
    assert_eq!(unchanged.last_read_at, healthy.last_read_at);
}

fn kill_after_first_reply(native: &Path) -> Vec<u8> {
    let mut frames = fs::File::open(native.join("frames")).unwrap();
    let mut events: Vec<Event> =
        std::iter::from_fn(|| connector::receive(&mut frames).unwrap()).collect();
    assert!(matches!(events.pop(), Some(Event::ReadFinished { .. })));
    let reads: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Source { source, .. } => Some(source.clone()),
            _ => None,
        })
        .enumerate()
        .map(|(index, source)| connector::PendingRead {
            request_id: index as u64 + 2,
            source,
        })
        .collect();
    write_frames(native, events);
    let mut expected = Vec::new();
    let mut buffer = Vec::new();
    for request in [
        connector::Request::Hello {
            version: connector::VERSION,
        },
        connector::Request::Configure {
            roots: vec![native.to_owned()],
            authoritative: true,
        },
        connector::Request::Scan {
            request_id: 1,
            sessions: None,
        },
        connector::Request::ReadBatch { reads },
    ] {
        connector::send(&mut expected, &mut buffer, &request).unwrap();
    }
    // Keep stdin open until the host requests both replies, then have the
    // kernel terminate the reader after one snapshot and part of the second.
    fs::write(
        native.join("reader"),
        format!(
            "#!/bin/sh\nbase=$(dirname \"$0\")\ncat \"$base/frames\"\ndd bs=1 count={} of=\"$base/requests\" 2>/dev/null\nkill -KILL \"$$\"\n",
            expected.len()
        ),
    )
    .unwrap();
    expected
}

fn recovering_reader(native: &Path) {
    launcher(native, "claude-code");
    native_frames(native, &[("saved", 1), ("interrupted", 1)], false);
    let mut frames = fs::File::open(native.join("frames")).unwrap();
    let mut events: Vec<Event> =
        std::iter::from_fn(|| connector::receive(&mut frames).unwrap()).collect();
    // The first pass committed "saved", so the next child sees one read.
    events.drain(5..8);
    for event in &mut events[5..] {
        match event {
            Event::Chat { request_id, .. }
            | Event::Messages { request_id, .. }
            | Event::ReadFinished { request_id, .. } => *request_id = 2,
            _ => panic!("expected read frames"),
        }
    }
    let seen_sources: Vec<_> = events[2..4]
        .iter()
        .map(|event| {
            let Event::Source { source, .. } = event else {
                panic!("expected a source");
            };
            Event::Source {
                source: source.clone(),
                request_id: 3,
            }
        })
        .collect();
    events.extend(seen_sources);
    events.push(Event::ScanFinished {
        request_id: 3,
        complete: true,
    });
    write_frames(native, events);
}

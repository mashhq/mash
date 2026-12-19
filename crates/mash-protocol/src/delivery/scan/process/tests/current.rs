use super::*;
use crate::delivery::scan::{Policy, run_scan, tests::recording_service};

#[tokio::test]
async fn a_replacement_native_reader_reuses_the_revision_checkpointed_by_current_read() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path();
    launcher(directory, "claude-code");
    native_frames(directory, &[("session", 2)], false);
    let mut input = fs::File::open(directory.join("frames")).unwrap();
    let mut events: Vec<Event> =
        std::iter::from_fn(|| connector::receive(&mut input).unwrap()).collect();
    let Event::Hello { read_current, .. } = &mut events[0] else {
        panic!("expected handshake");
    };
    *read_current = true;
    let Event::Source { source, .. } = &mut events[2] else {
        panic!("expected discovery");
    };
    source.revision = "1".into();
    write_frames(directory, events);
    let bundled = Catalog::from_readers(manifest::load(directory).unwrap());
    let (config, _) = recording_service(Some(mash_model::service_protocol::PROTOCOL), false).await;
    let options = IndexOptions {
        providers: [(Provider::ClaudeCode, vec![directory.to_owned()])].into(),
        roots_are_authoritative: false,
        since_days: None,
        reach: Reach::Everything,
    };
    let policy = Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 1,
    };
    let queue = directory.join("queue");
    let first = run_scan(
        &config,
        &queue,
        options.clone(),
        policy.clone(),
        Packages::default(),
        &bundled,
        false,
    )
    .await
    .unwrap();
    assert_eq!(first.uploaded_sources, 1);
    assert!(matches!(
        requests(directory).as_slice(),
        [_, _, _, connector::Request::ReadCurrent { reads }, _]
            if reads.len() == 1 && reads[0].source.revision == "1"
    ));

    native_frames(directory, &[("session", 2)], false);
    write_launcher(directory, "claude-code", "/dev/null");
    let overrides = std::collections::BTreeMap::from([(
        String::from("claude-code"),
        crate::config::ConfiguredConnector {
            package: directory.to_owned(),
            roots: Vec::new(),
            runtime_paths: Vec::new(),
            legacy_inbox: None,
            signed: None,
        },
    )]);
    #[cfg(target_os = "linux")]
    assert_eq!(
        crate::connectors::manifest::resolve("claude-code", &overrides["claude-code"])
            .unwrap()
            .watch_mount_points(&[]),
        [directory.canonicalize().unwrap()]
    );
    let second = run_scan(
        &config,
        &queue,
        options,
        policy,
        Packages {
            configured: Some(&overrides),
            include_custom: true,
            ..Packages::default()
        },
        &Catalog::default(),
        false,
    )
    .await
    .unwrap();
    assert_eq!((second.uploaded_sources, second.unchanged_sources), (0, 1));
}

#[tokio::test]
async fn a_missing_shipped_reader_does_not_stop_a_healthy_reader() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path();
    launcher(directory, "claude-code");
    native_frames(directory, &[("session", 2)], false);
    let bundled = Catalog::from_readers(manifest::load(directory).unwrap());
    let (config, _) = recording_service(Some(mash_model::service_protocol::PROTOCOL), false).await;
    let result = run_scan(
        &config,
        &directory.join("queue"),
        IndexOptions {
            providers: [
                (Provider::ClaudeCode, vec![directory.to_owned()]),
                (Provider::Codex, vec![directory.to_owned()]),
            ]
            .into(),
            roots_are_authoritative: false,
            since_days: None,
            reach: Reach::Everything,
        },
        Policy {
            attachments: crate::attachments::Configuration::default(),
            redaction: crate::redaction::Policy::ON,
            reread: false,
            parallel_reads: 1,
        },
        Packages::default(),
        &bundled,
        false,
    )
    .await
    .unwrap();
    assert_eq!(result.uploaded_sources, 1);
    assert_eq!(result.incomplete_scans, 1);
    assert_eq!(result.connector_failures[0].connector, "codex");
}

use super::*;
use crate::connectors::control::{ConnectorAction, Controls};
use crate::connectors::manifest::{self, Catalog};
use crate::delivery::scan::Packages;
mod crash;
mod current;
use axum::{Json, Router, routing::post};
use mash_ingest::{
    IndexOptions,
    connector::{Event, ReadOutcome},
    inbox,
    ingestion::{self, Outcome, Receipt, Source, Upload},
};
use mash_model::message_context::MessageContext;
use std::{
    fs,
    io::Write as _,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{Arc, Mutex},
};

const SDK_SNAPSHOT: &str = include_str!("../../../../../../exporter/tests/fixtures/snapshot.json");

fn package(path: &Path) {
    let export = inbox::decode(SDK_SNAPSHOT.as_bytes(), "reference", false).unwrap();
    let metadata = export.header.chat;
    let offered = connector::Source {
        key: "external/session/42".into(),
        revision: "update-1".into(),
        size_bytes: None,
        activity_ns: None,
    };
    let chat = serde_json::from_value(serde_json::to_value(metadata).unwrap()).unwrap();
    write_frames(
        path,
        [
            Event::Hello {
                version: connector::VERSION,
                watch: false,
                read_batch: false,
                read_current: false,
                parse_cache: false,
                watch_push: false,
            },
            Event::Configured {},
            Event::Source {
                request_id: 1,
                source: offered.clone(),
            },
            Event::ScanFinished {
                request_id: 1,
                complete: true,
            },
            Event::Chat {
                request_id: 2,
                chat,
            },
            Event::Messages {
                request_id: 2,
                rows: export.messages[..1].to_vec(),
            },
            Event::Messages {
                request_id: 2,
                rows: export.messages[1..].to_vec(),
            },
            Event::ReadFinished {
                request_id: 2,
                source: offered.clone(),
                outcome: ReadOutcome::Complete,
                malformed_records: 0,
                first_record_issue: None,
            },
        ],
    );
    write_launcher(path, "reference", "/dev/null");
}

fn write_frames(path: &Path, events: impl IntoIterator<Item = Event>) {
    let mut output = fs::File::create(path.join("frames")).unwrap();
    let mut buffer = Vec::new();
    for event in events {
        connector::send(&mut output, &mut buffer, &event).unwrap();
    }
    output.flush().unwrap();
}

fn launcher(path: &Path, id: &str) {
    write_launcher(path, id, r#""$base/requests""#);
}

fn write_launcher(path: &Path, id: &str, request_output: &str) {
    let launcher = path.join("reader");
    fs::write(
        &launcher,
        format!("#!/bin/sh\nbase=$(dirname \"$0\")\ncat \"$base/frames\"\ncat >{request_output}\n"),
    )
    .unwrap();
    fs::set_permissions(launcher, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        path.join("connectors.toml"),
        format!("protocol = 1\n[[connectors]]\nid = {id:?}\nexecutable = \"reader\"\n"),
    )
    .unwrap();
}

#[tokio::test]
async fn custom_pipe_preserves_sdk_chat_and_message_ids() {
    let root = tempfile::tempdir().unwrap();
    package(root.path());
    let uploads = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new().route(
        "/v1/ingestion",
        post({
            let uploads = Arc::clone(&uploads);
            move |Json(upload): Json<Upload>| {
                let uploads = Arc::clone(&uploads);
                async move {
                    upload.validate().unwrap();
                    uploads.lock().unwrap().push(upload.command);
                    Json(Receipt {
                        instance: upload.instance,
                        sequence: upload.sequence,
                        digest: upload.digest,
                        history_revision: upload.sequence,
                        outcome: Outcome::Applied,
                    })
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = SharedConfig {
        group_id: "group".into(),
        node_id: "machine".into(),
        api_url: format!("http://{}", listener.local_addr().unwrap()),
        token_env: "MASH_TEST_API_TOKEN".into(),
        publication_redaction: crate::redaction::Policy::ON,
    };
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let options = IndexOptions {
        providers: crate::provider::ProviderRoots::new(),
        roots_are_authoritative: true,
        since_days: Some(30),
        reach: Reach::Everything,
    };
    let policy = super::super::Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 1,
    };
    let connectors = [(
        "reference".into(),
        crate::config::ConfiguredConnector {
            package: root.path().to_owned(),
            roots: vec![root.path().to_owned()],
            runtime_paths: Vec::new(),
            legacy_inbox: None,
            signed: None,
        },
    )]
    .into();
    let queue = root.path().join("queue");
    let first = super::super::run(
        &config,
        &queue,
        options.clone(),
        policy.clone(),
        Packages {
            configured: Some(&connectors),
            include_custom: true,
            ..Packages::default()
        },
    )
    .await
    .unwrap();
    let second = super::super::run(
        &config,
        &queue,
        options,
        policy,
        Packages {
            configured: Some(&connectors),
            include_custom: true,
            ..Packages::default()
        },
    )
    .await
    .unwrap();
    assert_eq!((first.uploaded_sources, second.unchanged_sources), (1, 1));
    assert!(super::super::custom_scans(&queue, false).unwrap());
    let commands = uploads.lock().unwrap();
    assert_sdk_identity(&commands);
    server.abort();
}

fn assert_sdk_identity(commands: &[Command]) {
    let (source, chat) = commands
        .iter()
        .find_map(|command| match command {
            Command::BeginSource { source, chat, .. } => Some((source, chat)),
            _ => None,
        })
        .unwrap();
    assert_eq!(source.provider, Provider::Custom);
    assert_ne!(
        source.key,
        custom::source_key("another", "external/session/42")
    );
    assert_eq!(chat.id, "custom:reference:shared");
    assert_eq!(chat.created_at, Some(1000));
    let rows: Vec<_> = commands
        .iter()
        .filter_map(|command| match command {
            Command::AppendMessages { messages, .. } => Some(messages.as_slice()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(rows.len(), 4);
    let first = inbox::format::message_id("reference", "shared", "one");
    assert_eq!(rows[0].id, first);
    assert_eq!(rows[1].context, MessageContext::Parent { id: first });
    assert_eq!(rows[3].dialogue_text.as_deref(), Some(""));
}

#[tokio::test]
async fn an_invalid_package_does_not_prevent_later_connectors_from_indexing() {
    let root = tempfile::tempdir().unwrap();
    let reference = root.path().join("reference");
    let broken = root.path().join("broken");
    fs::create_dir(&reference).unwrap();
    fs::create_dir(&broken).unwrap();
    package(&reference);
    fs::write(broken.join("connectors.toml"), "invalid manifest").unwrap();
    let disabled = root.path().join("disabled");
    let connectors = [
        ("broken", broken),
        ("disabled", disabled),
        ("reference", reference),
    ]
    .into_iter()
    .map(|(id, package)| {
        (
            id.to_owned(),
            crate::config::ConfiguredConnector {
                package,
                roots: vec![root.path().to_owned()],
                runtime_paths: Vec::new(),
                legacy_inbox: None,
                signed: None,
            },
        )
    })
    .collect();
    let (config, _) = super::super::tests::recording_service(None, false).await;
    let queue = root.path().join("queue");
    Controls::change(&queue, "disabled", ConnectorAction::Disable, None).unwrap();
    let options = IndexOptions {
        providers: crate::provider::ProviderRoots::new(),
        roots_are_authoritative: true,
        since_days: None,
        reach: Reach::Everything,
    };
    let policy = super::super::Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 1,
    };
    let packages = Packages {
        configured: Some(&connectors),
        include_custom: true,
        ..Packages::default()
    };
    let result = super::super::run(&config, &queue, options.clone(), policy.clone(), packages)
        .await
        .unwrap();
    assert_eq!(result.uploaded_sources, 1);
    assert_eq!(result.incomplete_scans, 1);
    assert_eq!(result.connector_failures.len(), 1);
    assert_eq!(result.connector_failures[0].connector, "broken");
    assert_eq!(
        result.connector_failures[0].reason,
        "invalid connector manifest"
    );
    let result = super::super::run(
        &config,
        &queue,
        options,
        policy,
        Packages {
            only: &["reference".into(), "disabled".into()],
            ..packages
        },
    )
    .await
    .unwrap();
    assert_eq!(result.unchanged_sources, 1);
    assert!(result.connector_failures.is_empty());
}

#[tokio::test]
async fn rejected_delta_is_replayed_while_a_later_batch_reply_waits() {
    let root = tempfile::tempdir().unwrap();
    launcher(root.path(), "claude-code");
    let bundled = Catalog::from_readers(manifest::load(root.path()).unwrap());
    let (config, seen) =
        super::super::tests::recording_service(Some(mash_model::service_protocol::PROTOCOL), true)
            .await;
    let options = IndexOptions {
        providers: [(Provider::ClaudeCode, vec![root.path().to_owned()])].into(),
        roots_are_authoritative: false,
        since_days: None,
        reach: Reach::Everything,
    };
    let policy = super::super::Policy {
        attachments: crate::attachments::Configuration::default(),
        redaction: crate::redaction::Policy::ON,
        reread: false,
        parallel_reads: 2,
    };
    let queue = root.path().join("queue");
    native_frames(root.path(), &[("grown", 1)], false);
    let first = super::super::run_scan(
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
        requests(root.path()).as_slice(),
        [
            connector::Request::Hello { .. },
            connector::Request::Configure { .. },
            connector::Request::Scan { .. },
            connector::Request::Read { .. },
            connector::Request::Stop {},
        ]
    ));
    seen.lock().unwrap().clear();

    native_frames(root.path(), &[("grown", 2), ("next", 1)], true);
    let second = super::super::run_scan(
        &config,
        &queue,
        options,
        policy,
        Packages::default(),
        &bundled,
        false,
    )
    .await
    .unwrap();
    assert_eq!((second.uploaded_sources, second.rejected_sources), (2, 0));
    let sent: Vec<_> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|kind| kind.starts_with("begin") || kind.starts_with("commit"))
        .cloned()
        .collect();
    assert_eq!(
        sent,
        [
            "begin-delta",
            "commit-rejected",
            "begin-source",
            "commit-source",
            "begin-source",
            "commit-source",
        ]
    );
    assert!(matches!(requests(root.path()).as_slice(), [
        connector::Request::Hello { .. }, connector::Request::Configure { .. },
        connector::Request::Scan { .. }, connector::Request::SetParseCache { directory },
        connector::Request::ReadBatch { reads },
        connector::Request::Stop {},
    ] if reads.len() == 2 && *directory == queue.join("reader-cache")));
}

fn requests(path: &Path) -> Vec<connector::Request> {
    let mut input = fs::File::open(path.join("requests")).unwrap();
    std::iter::from_fn(|| connector::receive(&mut input).unwrap()).collect()
}

fn native_frames(path: &Path, history: &[(&str, u64)], cache: bool) {
    let mut events = vec![
        Event::Hello {
            version: connector::VERSION,
            watch: false,
            read_batch: true,
            read_current: false,
            parse_cache: true,
            watch_push: false,
        },
        Event::Configured {},
    ];
    let mut reads = Vec::new();
    for (offset, &(session, count)) in history.iter().enumerate() {
        let file = path.join(format!("{session}.jsonl"));
        let mut writer = fs::File::create(&file).unwrap();
        for id in 1..=count {
            let parent = (id > 1).then(|| (id - 1).to_string());
            let row = serde_json::json!({
                "type": "user", "sessionId": session, "uuid": id.to_string(), "parentUuid": parent,
                "message": {"role": "user", "content": id.to_string()},
            });
            writeln!(writer, "{row}").unwrap();
        }
        let chat = mash_ingest::parsers::parse_claude(&file)
            .unwrap()
            .chat
            .unwrap();
        let source = connector::Source {
            key: Source::from_native(Provider::ClaudeCode, &chat.source).key,
            revision: count.to_string(),
            size_bytes: None,
            activity_ns: Some(i64::try_from(count).unwrap()),
        };
        events.push(Event::Source {
            request_id: 1,
            source: source.clone(),
        });
        let request_id = offset as u64 + 2;
        let metadata = ingestion::Chat::from_parsed(&chat).unwrap().into();
        reads.extend([
            Event::Chat {
                request_id,
                chat: Box::new(metadata),
            },
            Event::Messages {
                request_id,
                rows: chat
                    .messages
                    .into_rows()
                    .unwrap()
                    .collect::<Result<_, _>>()
                    .unwrap(),
            },
            Event::ReadFinished {
                request_id,
                source,
                outcome: ReadOutcome::Complete,
                malformed_records: 0,
                first_record_issue: None,
            },
        ]);
    }
    events.push(Event::ScanFinished {
        request_id: 1,
        complete: true,
    });
    if cache {
        events.push(Event::ParseCacheConfigured { enabled: true });
    }
    events.extend(reads);
    write_frames(path, events);
}

use super::*;
use mash_ingest::{
    connector::{self, Event, ReadOutcome, Source},
    inbox,
};
use std::os::unix::fs::PermissionsExt;

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_pipe_takes_over_sdk_snapshot_and_append_sources_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let inbox = dir.path().join("inbox");
    let package = dir.path().join("package");
    fs::create_dir(&package).unwrap();
    // Filenames written by the old Python SDK for "shared" and "append".
    let snapshot = write(
        &inbox,
        "reference",
        "a4d26868017c0ccffe2efe50944ef4211834660cca834c6e9f86dec6a88246fa.json",
        SNAPSHOT,
    );
    let append = write(
        &inbox,
        "reference",
        "ae524b54d9b5acbe3bbf0a4f4825bae82bca8b0a474878c2713394ea284ef929.jsonl",
        LOG,
    );
    let fixture = Fixture::new(dir.path(), Provider::Custom, &inbox).await;
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 2);
    let prior = fixture.snapshot().await;
    let prior_keys = fixture.checkpoints();
    assert_legacy_checkpoint(&prior_keys, &snapshot);
    assert_legacy_checkpoint(&prior_keys, &append);

    let config = fixture.paths.config.as_ref().unwrap();
    let original = fs::read_to_string(config).unwrap();
    fs::write(
        config,
        format!(
            "{original}\n[connectors.reference]\npackage={package:?}\nroots=[{inbox:?}]\n[connectors.reference.legacy_inbox]\nroot={inbox:?}\nformats={{append='append-log'}}\n"
        ),
    )
    .unwrap();
    write_package(&package);
    frames(&package, "pipe-1", &[("unrelated", SNAPSHOT, false)]);
    assert!(fixture.index().await.is_err());
    fixture.assert_retained(&prior, &prior_keys).await;

    let updated = SNAPSHOT.replace("Hello", "Pipe took over");
    frames(
        &package,
        "pipe-1",
        &[("shared", &updated, false), ("append", LOG, true)],
    );
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 2);
    let before: Vec<protocol::MessageRecord> = serde_json::from_str(&prior).unwrap();
    let after = fixture.rows().await;
    assert_eq!(
        before
            .iter()
            .map(|message| (&message.chat_id, &message.id))
            .collect::<Vec<_>>(),
        after
            .iter()
            .map(|message| (&message.chat_id, &message.id))
            .collect::<Vec<_>>(),
    );
    assert!(
        after
            .iter()
            .any(|message| message.content == "Pipe took over")
    );
    let taken_over = fixture.checkpoints();
    assert_eq!(
        prior_keys.keys().collect::<Vec<_>>(),
        taken_over.keys().collect::<Vec<_>>()
    );
    assert_ne!(prior_keys, taken_over);
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 2);

    // Dropping the connector settings does not let the old exporter replace
    // the same contributions again. Other inbox exporters remain usable.
    let retained = fixture.snapshot().await;
    fs::write(config, &original).unwrap();
    fs::write(&snapshot, SNAPSHOT.replace("Hello", "Inbox resumed")).unwrap();
    fs::remove_file(append).unwrap();
    assert_eq!(fixture.index().await.unwrap().scanned_sources, 0);
    fixture.assert_retained(&retained, &taken_over).await;
    write(&inbox, "other", "snapshot.json", SNAPSHOT);
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 1);
    assert_eq!(search(&fixture, "Hello", "other").await.lexical.len(), 1);
    fs::write(
        config,
        format!("{original}\n[connectors.reference]\npackage={package:?}\nroots=[{inbox:?}]\n"),
    )
    .unwrap();
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, 3);
    fixture.cleanup().await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "requires disposable PostgreSQL and Qdrant via MASH_TEST_* endpoints"]
async fn native_postgres_killed_pipe_reader_retains_its_checkpoint_while_another_reader_commits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("inbox");
    let package = dir.path().join("package");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&package).unwrap();
    let fixture = Fixture::new(dir.path(), Provider::Custom, &root).await;
    let config = fixture.paths.config.as_ref().unwrap();
    let original = fs::read_to_string(config).unwrap();
    fs::write(
        config,
        format!("{original}\n[connectors.reference]\npackage={package:?}\nroots=[{root:?}]\n"),
    )
    .unwrap();
    write_package(&package);
    frames(&package, "initial", &[("shared", SNAPSHOT, false)]);
    assert_eq!(fixture.index().await.unwrap().uploaded_sources, 1);
    let checkpoints = fixture.checkpoints();
    assert_eq!(checkpoints.len(), 1);
    let (source, checkpoint) = checkpoints.first_key_value().unwrap();

    write(&root, "other", "snapshot.json", SNAPSHOT);
    let updated = SNAPSHOT.replace("Hello", "Recovered pipe message");
    frames(&package, "updated", &[("shared", &updated, false)]);
    interrupt_reader_before_finish(&package);
    let interrupted = fixture.index().await.unwrap();
    assert_eq!(interrupted.uploaded_sources, 1);
    assert_eq!(interrupted.connector_failures.len(), 1);
    assert_eq!(interrupted.connector_failures[0].connector, "reference");
    assert_eq!(&fixture.checkpoints()[source], checkpoint);
    assert_eq!(
        search(&fixture, "Hello", "reference").await.lexical.len(),
        1
    );
    assert_eq!(search(&fixture, "Hello", "other").await.lexical.len(), 1);

    write_package(&package);
    let resumed = fixture.index().await.unwrap();
    assert_eq!(
        (resumed.uploaded_sources, resumed.unchanged_sources),
        (1, 1)
    );
    assert!(resumed.connector_failures.is_empty());
    assert_ne!(&fixture.checkpoints()[source], checkpoint);
    assert_eq!(
        search(&fixture, "Recovered pipe message", "reference")
            .await
            .lexical
            .len(),
        1
    );
    assert!(
        search(&fixture, "Hello", "reference")
            .await
            .lexical
            .is_empty()
    );
    fixture.cleanup().await;
}

#[cfg(target_os = "linux")]
fn interrupt_reader_before_finish(package: &Path) {
    // Reply in protocol order and wait until the host requests the snapshot.
    // Leave out ReadFinished so the new messages cannot be committed.
    let script = r#"#!/usr/bin/python3
import json
import os
from pathlib import Path
import signal
import sys

def frame(stream):
    header = stream.read(4)
    return header + stream.read(int.from_bytes(header, 'little'))

with Path(__file__).with_name('frames').open('rb') as replies:
    for kind, count in [('hello', 1), ('configure', 1), ('scan', 2), ('read', 2)]:
        assert json.loads(frame(sys.stdin.buffer)[4:])['type'] == kind
        for _ in range(count):
            sys.stdout.buffer.write(frame(replies))
        sys.stdout.buffer.flush()
    os.kill(os.getpid(), signal.SIGKILL)
"#;
    fs::write(package.join("reader"), script).unwrap();
}

fn assert_legacy_checkpoint(checkpoints: &std::collections::BTreeMap<String, Stamp>, path: &Path) {
    let history = mash_ingest::HistorySource::file(path);
    let source = mash_ingest::ingestion::Source::from_native(Provider::Custom, &history.identity);
    let native = history.stamp().unwrap();
    let expected = Stamp::from_native(Provider::Custom, &native).unwrap();
    let actual = &checkpoints[&format!("custom:{}", source.key)];
    assert_eq!(actual.size_bytes, expected.size_bytes);
    assert_eq!(actual.modified_ns, expected.modified_ns);
    assert_eq!(
        actual.interpretation_version,
        expected.interpretation_version
    );
    assert!(actual.fingerprint.ends_with(&expected.fingerprint));
}

fn write_package(package: &Path) {
    let executable = package.join("reader");
    fs::write(
        &executable,
        "#!/bin/sh\nbase=$(dirname \"$0\")\ncat \"$base/frames\"\ncat >/dev/null\n",
    )
    .unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        package.join("connectors.toml"),
        "protocol=1\n[[connectors]]\nid='reference'\nexecutable='reader'\n",
    )
    .unwrap();
}

fn frames(package: &Path, revision: &str, chats: &[(&str, &str, bool)]) {
    let mut pipe = fs::File::create(package.join("frames")).unwrap();
    let mut buffer = Vec::new();
    let mut send = |event| connector::send(&mut pipe, &mut buffer, &event).unwrap();
    send(Event::Hello {
        version: connector::VERSION,
        watch: false,
        watch_push: false,
        read_batch: false,
        read_current: false,
        parse_cache: false,
    });
    send(Event::Configured {});
    let sources: Vec<_> = chats
        .iter()
        .map(|(key, _, _)| Source {
            key: (*key).into(),
            revision: revision.into(),
            size_bytes: None,
            activity_ns: None,
        })
        .collect();
    for source in &sources {
        send(Event::Source {
            request_id: 1,
            source: source.clone(),
        });
    }
    send(Event::ScanFinished {
        request_id: 1,
        complete: true,
    });
    for (index, ((_, data, append), source)) in chats.iter().zip(sources).enumerate() {
        let export = inbox::decode(data.as_bytes(), "reference", *append).unwrap();
        let request_id = index as u64 + 2;
        send(Event::Chat {
            request_id,
            chat: serde_json::from_value(serde_json::to_value(export.header.chat).unwrap())
                .unwrap(),
        });
        send(Event::Messages {
            request_id,
            rows: export.messages,
        });
        send(Event::ReadFinished {
            request_id,
            source,
            outcome: ReadOutcome::Complete,
            malformed_records: 0,
            first_record_issue: None,
        });
    }
    pipe.flush().unwrap();
}

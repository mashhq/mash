use super::{FIRST_QUERY, Fixture, Provider, fixture_files, search};
use mash_ingest::ingestion::{Chat, Command, Outcome, Selection, Source, Stamp, Upload};
use std::{path::Path, time::Instant};

const CHATS: u64 = 32;
const MESSAGES: u64 = 125;

fn source_commands(root: &Path) -> Vec<[Command; 3]> {
    let mut paths: Vec<_> = std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort_unstable();
    paths
        .into_iter()
        .enumerate()
        .map(|(index, path)| {
            let parsed = mash_ingest::parsers::parse_codex(&path)
                .unwrap()
                .chat
                .unwrap();
            let attempt = format!("source-{index}");
            let messages: Vec<_> = parsed
                .messages
                .rows()
                .unwrap()
                .map(|row| row.unwrap().into_owned())
                .collect();
            [
                Command::BeginSource {
                    scan: "scan".into(),
                    attempt: attempt.clone(),
                    source: Source::from_native(Provider::Codex, &parsed.source),
                    stamp: Stamp {
                        size_bytes: std::fs::metadata(path).unwrap().len(),
                        modified_ns: 1,
                        fingerprint: "benchmark".into(),
                        interpretation_version: mash_ingest::certificate::interpretation_version(
                            Provider::Codex,
                        ),
                    },
                    chat: Box::new(Chat::from_parsed(&parsed).unwrap()),
                    base: None,
                },
                Command::AppendMessages {
                    attempt: attempt.clone(),
                    offset: 0,
                    messages,
                },
                Command::CommitSource {
                    attempt,
                    messages: MESSAGES,
                },
            ]
        })
        .collect()
}

#[tokio::test]
#[ignore = "manual timing on disposable PostgreSQL and Qdrant"]
async fn benchmark_ingestion_commit_widths() {
    let root = tempfile::tempdir().unwrap();
    let histories = root.path().join("histories");
    fixture_files(&histories, CHATS, MESSAGES, false);
    let sources = source_commands(&histories);
    let command =
        |sequence, command| Upload::new("batch-benchmark".into(), sequence, command).unwrap();
    let start = command(
        1,
        Command::StartScan {
            scan: "scan".into(),
            provider: Provider::Codex,
            interpretation_version: mash_ingest::certificate::interpretation_version(
                Provider::Codex,
            ),
            authoritative: true,
            cutoff_modified_ns: None,
            selection: Selection::Everything,
        },
    );
    let uploads: Vec<_> = sources
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, item)| command(index as u64 + 2, item))
        .collect();
    let finish = command(
        uploads.len() as u64 + 2,
        Command::FinishScan {
            scan: "scan".into(),
            complete: true,
        },
    );
    let directory = tempfile::tempdir().unwrap();
    let fixture = Fixture::new(directory.path(), Provider::Codex, &histories).await;
    let store = &fixture.service.store;
    let identity = &fixture.service.identity;
    for (run, widths) in [[1, 2, 4, 8, 16, 32], [32, 16, 8, 4, 2, 1]]
        .into_iter()
        .enumerate()
    {
        for width in widths {
            store.ingest(identity, &start).await.unwrap();
            let started = Instant::now();
            for group in uploads.chunks(width * 3) {
                let receipts = store.ingest_batch(identity, group).await.unwrap();
                assert_eq!(receipts.len(), group.len());
                for (upload, receipt) in group.iter().zip(receipts) {
                    upload.verify_receipt(&receipt).unwrap();
                    assert_eq!(receipt.outcome, Outcome::Applied);
                }
            }
            let apply_ms = started.elapsed().as_millis();
            store.ingest(identity, &finish).await.unwrap();
            assert!(search(&fixture, FIRST_QUERY).await);
            let search_ms = started.elapsed().as_millis();
            println!(
                "commit_sweep run={run} sources={width} apply_ms={apply_ms} search_ms={search_ms}"
            );
            let retired = store.retire(identity).await.unwrap();
            assert_eq!(retired.chats, CHATS);
            assert_eq!(retired.messages, CHATS * MESSAGES);
            store.admit(identity).await.unwrap();
        }
    }
    fixture.service.cleanup().await;
}

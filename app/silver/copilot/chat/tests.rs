use super::*;
use crate::silver::index;
use crate::storage::Storage;
use serde_json::json;

mod appended;
mod parts;

use mash_silver::test_support::copilot_chat::*;

#[test]
fn indexing_refreshes_wal_catalog_and_transcript_with_atomic_retry() {
    let f = Fixture::new(false);
    f.write("json", &session().to_string());
    let database = f.dir.path().join("index.sqlite3");
    let mut storage = Storage::open_writer(&database).unwrap();
    let options = f.options();
    index(&mut storage, &options).unwrap();
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().searchable_messages, 2);
    assert!(
        !crate::storage::test_support::projections_with_text(
            &storage,
            "importer",
            Some(Provider::Copilot)
        )
        .is_empty()
    );
    for text in [
        "privatetoolmarker",
        "privatefirstthought",
        "privatefuturemarker",
    ] {
        assert!(
            crate::storage::test_support::projections_with_text(&storage, text, None).is_empty()
        );
    }
    let source = f.sources().unwrap().remove(0);
    let stamp = source.stamp().unwrap();
    f.write(
        "jsonl",
        &log(&[
            json!({"kind":0,"v":session()}),
            json!({"kind":1,"k":["requests",0,"message","text"],"v":"structural variants"}),
        ]),
    );
    assert!(stamp.verify(&source.identity).is_err());
    let prior = storage.counts().unwrap().messages;
    std::fs::OpenOptions::new()
        .append(true)
        .open(f.chats.join("chat-session.jsonl"))
        .unwrap()
        .write_all(b"{\"kind\":")
        .unwrap();
    drop(storage);
    let mut storage = Storage::open_writer(&database).unwrap();
    let partial = index(&mut storage, &options).unwrap();
    assert_eq!(
        (partial.rejected_sources, partial.malformed_records),
        (1, 1)
    );
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().messages, prior);
    assert!(
        !crate::storage::test_support::projections_with_text(&storage, "importer", None).is_empty()
    );
    f.write(
        "jsonl",
        &log(&[
            json!({"kind":0,"v":session()}),
            json!({"kind":1,"k":["requests",0,"message","text"],"v":"structural variants"}),
        ]),
    );
    drop(storage);
    let mut storage = Storage::open_writer(&database).unwrap();
    index(&mut storage, &options).unwrap();
    storage.commit_writer().unwrap();
    assert!(
        crate::storage::test_support::projections_with_text(&storage, "importer", None).is_empty()
    );
    assert!(
        !crate::storage::test_support::projections_with_text(&storage, "structural", None)
            .is_empty()
    );
    storage
        .with_publication_snapshot(|snapshot| {
            snapshot.visit(crate::shared::protocol::BatchKind::Messages, |batch| {
                let crate::shared::protocol::Batch::Messages { records } = batch else {
                    panic!("messages");
                };
                assert_eq!(records.len(), 6);
                assert!(records.iter().any(|record| {
                    record.projection == "Validate mutation metadata before importing."
                }));
                Ok(())
            })
        })
        .unwrap();
    f.catalog(&json!({}));
    drop(storage);
    let mut storage = Storage::open_writer(&database).unwrap();
    index(&mut storage, &options).unwrap();
    storage.commit_writer().unwrap();
    assert_eq!(
        storage.counts().unwrap().messages,
        0,
        "catalog removal owns deletion despite retained files"
    );
}

use std::io::Write;

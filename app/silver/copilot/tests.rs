use super::*;
use crate::{
    silver::{IndexOptions, index, source_stamp_for},
    storage::Storage,
};
use serde_json::json;
use std::io::Write;

mod identities;

use mash_silver::test_support::copilot::{fixture, record, write};

fn options(path: &Path) -> IndexOptions {
    IndexOptions {
        providers: [(Provider::Copilot, vec![path.to_path_buf()])].into(),
        roots_are_authoritative: true,
        since_days: None,
    }
}

#[test]
fn local_routing_and_views_exclude_subagents_and_reconcile_native_rewinds() {
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("events.jsonl");
    write(&history, &fixture());
    // Recursive discovery must not mistake other Copilot JSONL artifacts for history.
    std::fs::write(dir.path().join("requests.jsonl"), "not a session").unwrap();
    let sources = super::super::discovery::discover_history_files(
        Provider::Copilot,
        &[dir.path().into()],
        true,
    )
    .unwrap();
    assert_eq!(sources.sources.len(), 1);
    let database = dir.path().join("index.sqlite3");
    let mut storage = Storage::open_writer(&database).unwrap();
    index(&mut storage, &options(dir.path())).unwrap();
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().messages, 12);
    assert_eq!(storage.counts().unwrap().searchable_messages, 3);
    let chat = parse(&history).unwrap().chat.unwrap();
    let followup = crate::storage::test_support::projections_with_text(
        &storage,
        "structural",
        Some(Provider::Copilot),
    )
    .remove(0);
    let context = storage.view(&followup.id, 10).unwrap();
    assert!(context.iter().any(|m| m.content.contains("cBioPortal")));
    assert!(!context.iter().any(|m| m.content.contains("subagent")));
    for marker in [
        "privatetoolmarker",
        "privateskillmarker",
        "privateautopilotmarker",
    ] {
        assert!(
            crate::storage::test_support::projections_with_text(&storage, marker, None).is_empty()
        );
    }
    storage
        .with_publication_snapshot(|snapshot| {
            snapshot.visit(crate::shared::protocol::BatchKind::Messages, |batch| {
                let crate::shared::protocol::Batch::Messages { records } = batch else {
                    panic!("message batch")
                };
                assert_eq!(records.len(), 12);
                for record in records {
                    let native = chat
                        .messages
                        .inline()
                        .iter()
                        .find(|m| m.id == record.id)
                        .unwrap();
                    assert_eq!(record.context, native.context);
                    assert_eq!(record.chat_id, chat.id);
                }
                Ok(())
            })
        })
        .unwrap();
    drop(storage);
    write(&history, &fixture()[..4]);
    let mut storage = Storage::open_writer(&database).unwrap();
    let summary = index(&mut storage, &options(&history)).unwrap();
    storage.commit_writer().unwrap();
    assert_eq!(summary.removed_messages, 8);
    assert_eq!(storage.counts().unwrap().messages, 4);
    assert!(
        crate::storage::test_support::projections_with_text(&storage, "structural", None)
            .is_empty()
    );
}

#[test]
fn malformed_refresh_preserves_history_and_checkpoint_until_retry() {
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("events.jsonl");
    write(&history, &fixture());
    let database = dir.path().join("index.sqlite3");
    let mut storage = Storage::open_writer(&database).unwrap();
    index(&mut storage, &options(&history)).unwrap();
    storage.commit_writer().unwrap();
    drop(storage);
    let source = SourceIdentity::file(&history);
    let stamp = source_stamp_for(&source).unwrap();
    std::fs::OpenOptions::new()
        .append(true)
        .open(&history)
        .unwrap()
        .write_all(b"{\"type\":")
        .unwrap();
    let mut storage = Storage::open_writer(&database).unwrap();
    let partial = index(&mut storage, &options(&history)).unwrap();
    assert_eq!(
        (partial.rejected_sources, partial.malformed_records),
        (1, 1)
    );
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().messages, 12);
    assert!(
        storage
            .source_checkpoint_matches(Provider::Copilot, &source, &stamp)
            .unwrap()
    );
    drop(storage);
    let mut valid = fixture();
    valid.push(record(
        "new",
        "assistant.message",
        json!({"messageId":"new","content":"Structural variant validation is complete."}),
    ));
    write(&history, &valid);
    let mut storage = Storage::open_writer(&database).unwrap();
    assert_eq!(
        index(&mut storage, &options(&history))
            .unwrap()
            .changed_messages,
        1
    );
    storage.commit_writer().unwrap();
    assert_eq!(storage.counts().unwrap().messages, 13);
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL, Qdrant, and explicitly installed MASH_TEST_MODELS_DIR"]
async fn core_retrieves_native_copilot_prose_with_real_models() {
    use crate::core::{IndexRequest, Operation, Paths, Request, Response};
    let dir = tempfile::tempdir().unwrap();
    let history = dir.path().join("events.jsonl");
    write(&history, &fixture());
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let service = mash_server::test_support::Service::start_with_models(dir.path(), &models).await;
    let config = dir.path().join("config.toml");
    std::fs::write(
        &config,
        toml::to_string(&toml::toml! {
            version=1
            providers={copilot={roots=[(history.to_str().unwrap())]}}
            index={all_history=true}
            server={
                api_url=(service.url.as_str()),
                group_id=(service.identity.group_id.as_str()),
                node_id=(service.identity.node_id.as_str()),
                token_env="PATH"
            }
        })
        .unwrap(),
    )
    .unwrap();
    let paths = Paths {
        config: Some(config),
        db: None,
        models_dir: Some(models),
    };
    crate::core::execute(Request {
        paths: paths.clone(),
        operation: Operation::Index(IndexRequest::default()),
    })
    .await
    .unwrap();
    for query in ["cbioportal importer", "structural variants"] {
        let Response::Search(search) = crate::core::execute(Request {
            paths: paths.clone(),
            operation: Operation::Search {
                fusion: crate::views::config::FusionOverrides::default(),
                ranking: None,
                vector_search: None,
                diagnostics: false,
                query: query.into(),
                intent: None,
                limit: Some(5),
                offset: 0,
                unit: Some(crate::search_results::SearchUnit::Chats),
                filters: Box::new(crate::search_filter::Selection {
                    provider: vec![Provider::Copilot],
                    ..Default::default()
                }),
            },
        })
        .await
        .unwrap() else {
            panic!("search")
        };
        let crate::search_results::Results::Chats(threads) = search.results else {
            panic!("chats")
        };
        assert_eq!(threads.len(), 1, "{query}");
        assert_eq!(threads[0].provider, Provider::Copilot);
    }
    service.cleanup().await;
}

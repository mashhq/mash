use super::*;
use crate::silver::{index, source_stamp_for};
use crate::storage::Storage;

mod enrichment;
mod memory;
mod parts;

use mash_silver::test_support::opencode::*;

#[test]
fn wal_refresh_deletion_and_malformed_history_preserve_index_consistency() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    let local = directory.path().join("index.sqlite3");
    let mut writer = Storage::open_writer(&local).unwrap();
    index(&mut writer, &options(&path)).unwrap();
    writer.commit_writer().unwrap();
    drop(writer);
    let main = std::fs::read(&path).unwrap();
    let mut writer = Storage::open_writer(&local).unwrap();
    assert_eq!(
        index(&mut writer, &options(&path))
            .unwrap()
            .checkpoint_skipped_sources,
        2
    );
    writer.commit_writer().unwrap();
    drop(writer);
    upstream
        .execute(
            "UPDATE part SET data=?1 WHERE id='part1'",
            [r#"{"type":"text","text":"updated WAL evidence"}"#],
        )
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), main);
    let mut writer = Storage::open_writer(&local).unwrap();
    assert_eq!(
        index(&mut writer, &options(&path))
            .unwrap()
            .changed_messages,
        1
    );
    writer.commit_writer().unwrap();
    drop(writer);
    upstream
        .execute(
            "UPDATE session_message SET data='not-json' WHERE id='user'",
            [],
        )
        .unwrap();
    let mut writer = Storage::open_writer(&local).unwrap();
    assert!(index(&mut writer, &options(&path)).is_err());
    drop(writer);
    let writer = Storage::open_writer(&local).unwrap();
    assert_eq!(
        crate::storage::test_support::projections_with_text(
            &writer,
            "updated",
            Some(Provider::Opencode)
        )
        .len(),
        1
    );
    drop(writer);
    upstream
        .execute(
            "UPDATE session_message SET data=?1 WHERE id='user'",
            [r#"{"text":"Fix the cBioPortal importer"}"#],
        )
        .unwrap();
    upstream.execute_batch("DELETE FROM session WHERE id='beta'; DELETE FROM message WHERE session_id='beta'; DELETE FROM part WHERE session_id='beta';").unwrap();
    let mut writer = Storage::open_writer(&local).unwrap();
    assert_eq!(index(&mut writer, &options(&path)).unwrap().purged_chats, 1);
    writer.commit_writer().unwrap();
    assert_eq!(writer.counts().unwrap().chats, 1);
}

#[test]
fn session_horizon_and_attachments_do_not_promote_operational_text() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("opencode.db");
    let upstream = fixture(&path);
    let now = i64::try_from(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    upstream
        .execute("UPDATE session SET time_updated=?1 WHERE id='alpha'", [now])
        .unwrap();
    upstream
        .execute("UPDATE session SET time_updated=1000 WHERE id='beta'", [])
        .unwrap();
    upstream.execute("UPDATE session_message SET data=?1 WHERE id='user'",[r#"{"text":"Fix the cBioPortal importer","files":[{"uri":"file:///private.txt","name":"attachmentmarker","description":"contextmarker"}]}"#]).unwrap();
    let sources = discover(&path).unwrap();
    let message = parse(&sources[0].identity)
        .unwrap()
        .chat
        .unwrap()
        .messages
        .inline_mut()
        .remove(0);
    assert!(message.content.contains("attachmentmarker"));
    assert_eq!(
        message.dialogue_text.as_deref(),
        Some("Fix the cBioPortal importer")
    );
    let mut writer = Storage::open_writer(&directory.path().join("index.sqlite3")).unwrap();
    let mut options = options(&path);
    options.since_days = Some(1);
    let summary = index(&mut writer, &options).unwrap();
    writer.commit_writer().unwrap();
    assert_eq!(summary.processed_files, 1);
    assert_eq!(summary.processed_bytes, sources[0].estimated_bytes.unwrap());
    assert_eq!(writer.counts().unwrap().chats, 1);
    assert!(
        crate::storage::test_support::projections_with_text(&writer, "attachmentmarker", None)
            .is_empty()
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL, Qdrant, and explicitly installed MASH_TEST_MODELS_DIR"]
async fn core_indexes_searches_and_views_native_opencode_threads() {
    use crate::core::{IndexRequest, Operation, Paths, Request, Response};
    let directory = tempfile::tempdir().unwrap();
    let history = directory.path().join("opencode.db");
    let _upstream = fixture(&history);
    let models = std::path::PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    let service =
        mash_server::test_support::Service::start_with_models(directory.path(), &models).await;
    let config = directory.path().join("config.toml");
    std::fs::write(
        &config,
        toml::to_string(&toml::toml! {
            version=1
            providers={opencode={roots=[(history.to_str().unwrap())]}}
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
    let Response::Search(response) = crate::core::execute(Request {
        paths: paths.clone(),
        operation: Operation::Search {
            fusion: crate::views::config::FusionOverrides::default(),
            ranking: None,
            vector_search: None,
            diagnostics: false,
            query: "cbioportal importer".into(),
            intent: None,
            limit: Some(5),
            offset: 0,
            unit: Some(crate::search_results::SearchUnit::Chats),
            filters: Box::new(crate::search_filter::Selection {
                provider: vec![Provider::Opencode],
                ..Default::default()
            }),
        },
    })
    .await
    .unwrap() else {
        panic!("search response")
    };
    let crate::search_results::Results::Chats(threads) = response.results else {
        panic!("chats")
    };
    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].provider, Provider::Opencode);
    assert_eq!(
        threads[0].metadata.repository.as_deref(),
        Some("/work/repository")
    );
    let Response::View(view) = crate::core::execute(Request {
        paths,
        operation: Operation::View {
            id: threads[0].matches[0].message_id.clone(),
            context: 5,
            node: None,
        },
    })
    .await
    .unwrap() else {
        panic!("view response")
    };
    assert_eq!(view.messages.len(), 5);
    assert!(
        view.messages
            .iter()
            .any(|m| m.content.contains("toolmarker"))
    );
    service.cleanup().await;
}

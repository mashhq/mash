//! A repeatable Codex workload for comparing index passes.

use super::{Fixture, Provider};
use mash_app::shared::protocol;
use serde_json::json;
use std::{
    fs::{self, File, OpenOptions},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    time::Instant,
};

mod batch_sweep;

const FIRST_QUERY: &str = "backfillcopper";
const CHANGE_QUERY: &str = "incrementalcopper";

fn write_message(out: &mut impl Write, user: bool, text: &str) {
    let role = if user { "user" } else { "assistant" };
    let kind = if role == "user" {
        "input_text"
    } else {
        "output_text"
    };
    writeln!(
        out,
        "{}",
        json!({
            "timestamp":"2026-12-01T10:00:00Z",
            "type":"response_item",
            "payload":{"type":"message","role":role,"content":[{"type":kind,"text":text}]}
        })
    )
    .unwrap();
}

fn fixture_files(root: &Path, chats: u64, messages: u64, long_turn: bool) -> PathBuf {
    fs::create_dir(root).unwrap();
    for chat in 0..chats {
        let id = format!("10000000-0000-4000-8000-{chat:012}");
        let path = root.join(format!("rollout-2026-12-01T10-00-00-{id}.jsonl"));
        let mut out = BufWriter::new(File::create(path).unwrap());
        writeln!(
            out,
            "{}",
            json!({
                "timestamp":"2026-12-01T10:00:00Z",
                "type":"session_meta",
                "payload":{"id":id,"cwd":"/synthetic/connector-benchmark"}
            })
        )
        .unwrap();
        for index in 0..messages {
            let marker = if chat == 0 && index == 0 {
                FIRST_QUERY
            } else {
                "ordinary"
            };
            let text = format!(
                "{marker} chat {chat} message {index} {}",
                "Reconcile the import report with the edited record and verify the resulting invoice. "
                    .repeat(8)
            );
            let user = index == 0 || (!long_turn && index.is_multiple_of(2));
            write_message(&mut out, user, &text);
        }
        out.flush().unwrap();
    }
    root.join("rollout-2026-12-01T10-00-00-10000000-0000-4000-8000-000000000000.jsonl")
}

async fn search(fixture: &Fixture, query: &str) -> bool {
    let candidates = fixture
        .service
        .store
        .search(
            &fixture.service.identity,
            protocol::Search {
                match_mode: mash_app::views::matching::Mode::Strict,
                vector_policy: None,
                intent: mash_app::views::exact::Intent::ExactMention,
                unit: mash_app::search_results::SearchUnit::Messages,
                query: query.into(),
                generation: mash_app::views::retrieval::default_generation(),
                vector: Vec::new(),
                provider: None,
                days: None,
                exclude_self: false,
                filter: None,
            },
        )
        .await
        .unwrap();
    candidates
        .lexical
        .iter()
        .any(|hit| hit.content.contains(query))
}

#[tokio::test]
#[ignore = "manual timing on disposable PostgreSQL and Qdrant"]
async fn benchmark_cold_and_incremental_codex_index() {
    benchmark(24, 500, false).await;
}

#[tokio::test]
#[ignore = "manual timing on disposable PostgreSQL and Qdrant"]
async fn benchmark_cold_and_incremental_codex_index_many_chats() {
    benchmark(96, 125, false).await;
}

#[tokio::test]
#[ignore = "manual timing on disposable PostgreSQL and Qdrant"]
async fn benchmark_cold_and_incremental_codex_index_single_chat() {
    benchmark(1, 125, false).await;
    benchmark(1, 500, false).await;
}

#[tokio::test]
#[ignore = "manual timing on disposable PostgreSQL and Qdrant"]
async fn benchmark_cold_and_incremental_codex_index_wide_uploads() {
    benchmark(4, 4096, false).await;
}

#[tokio::test]
#[ignore = "manual timing on disposable PostgreSQL and Qdrant"]
async fn benchmark_cold_and_incremental_codex_index_long_turn() {
    benchmark(1, 8192, true).await;
}

#[tokio::test]
#[ignore = "manual timing on disposable PostgreSQL and Qdrant with installed model assets"]
async fn benchmark_dense_codex_backfill() {
    let models = PathBuf::from(std::env::var_os("MASH_TEST_MODELS_DIR").unwrap());
    benchmark_dense(&models).await;
}

async fn benchmark(chat_count: u64, messages_per_chat: u64, long_turn: bool) {
    mash_search::observability::initialize();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("sessions");
    let append_to = fixture_files(&root, chat_count, messages_per_chat, long_turn);
    let fixture = Fixture::new(directory.path(), Provider::Codex, &root).await;
    let cold = Instant::now();
    let result = fixture.index().await.unwrap();
    let cold_index_ms = cold.elapsed().as_millis();
    assert_eq!(result.uploaded_sources, chat_count);
    let history = fixture.service.store.history();
    assert_eq!(
        history
            .chats(&fixture.service.identity)
            .await
            .unwrap()
            .len() as u64,
        chat_count
    );
    let cold_history_ms = cold.elapsed().as_millis();
    assert!(search(&fixture, FIRST_QUERY).await);
    let cold_search_ms = cold.elapsed().as_millis();
    assert_eq!(
        fixture.rows().await.len() as u64,
        chat_count * messages_per_chat
    );
    let cold_semantic_search_ms: Option<u128> = None;

    let noop = Instant::now();
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, chat_count);
    let noop_ms = noop.elapsed().as_millis();
    write_message(
        &mut OpenOptions::new().append(true).open(append_to).unwrap(),
        !long_turn && messages_per_chat.is_multiple_of(2),
        CHANGE_QUERY,
    );
    let warm = Instant::now();
    let result = fixture.index().await.unwrap();
    let warm_index_ms = warm.elapsed().as_millis();
    assert_eq!(
        (result.uploaded_sources, result.unchanged_sources),
        (1, chat_count - 1)
    );
    let chats = history.chats(&fixture.service.identity).await.unwrap();
    let updated = chats
        .iter()
        .find(|chat| chat.id.contains("10000000-0000-4000-8000-000000000000"))
        .unwrap();
    let rows = history
        .chat_messages(&fixture.service.identity, &updated.id)
        .await
        .unwrap();
    assert_eq!(rows.len() as u64, messages_per_chat + 1);
    assert!(rows.iter().any(|row| row.projection.contains(CHANGE_QUERY)));
    let warm_history_ms = warm.elapsed().as_millis();
    assert!(search(&fixture, CHANGE_QUERY).await);
    let warm_search_ms = warm.elapsed().as_millis();
    assert_eq!(chats.len() as u64, chat_count);
    let report = json!({
        "chats":chat_count,"initial_messages":chat_count * messages_per_chat,"dense":false,
        "cold_index_ms":cold_index_ms,"cold_history_ms":cold_history_ms,"cold_search_ms":cold_search_ms,
        "cold_semantic_search_ms":cold_semantic_search_ms,
        "noop_ms":noop_ms,
        "warm_index_ms":warm_index_ms,"warm_history_ms":warm_history_ms,"warm_search_ms":warm_search_ms,
    });
    println!("{report}");
    fixture.cleanup().await;
}

async fn benchmark_dense(models: &Path) {
    const CHATS: u64 = 24;
    const MESSAGES: u64 = 500;
    mash_search::observability::initialize();
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("sessions");
    let append_to = fixture_files(&root, CHATS, MESSAGES, false);
    let service =
        mash_server::test_support::Service::start_with_models(directory.path(), models).await;
    let fixture = Fixture::configured(
        directory.path(),
        Provider::Codex,
        &root,
        service,
        Some(models),
    );
    let cold = Instant::now();
    let result = fixture.index().await.unwrap();
    let cold_index_ms = cold.elapsed().as_millis();
    assert_eq!(result.uploaded_sources, CHATS);
    let history = fixture.service.store.history();
    assert_eq!(
        history
            .chats(&fixture.service.identity)
            .await
            .unwrap()
            .len() as u64,
        CHATS
    );
    let cold_history_ms = cold.elapsed().as_millis();
    assert!(search(&fixture, FIRST_QUERY).await);
    let cold_search_ms = cold.elapsed().as_millis();
    assert_eq!(fixture.rows().await.len() as u64, CHATS * MESSAGES);
    let cold_semantic_search_ms = Some(semantic_search(&fixture).await);

    let noop = Instant::now();
    assert_eq!(fixture.index().await.unwrap().unchanged_sources, CHATS);
    let noop_ms = noop.elapsed().as_millis();
    write_message(
        &mut OpenOptions::new().append(true).open(append_to).unwrap(),
        // Main's dense run appended message index 500, an even index: a user message.
        true,
        CHANGE_QUERY,
    );
    let warm = Instant::now();
    let result = fixture.index().await.unwrap();
    let warm_index_ms = warm.elapsed().as_millis();
    assert_eq!(
        (result.uploaded_sources, result.unchanged_sources),
        (1, CHATS - 1)
    );
    let chats = history.chats(&fixture.service.identity).await.unwrap();
    let updated = chats
        .iter()
        .find(|chat| chat.id.contains("10000000-0000-4000-8000-000000000000"))
        .unwrap();
    let rows = history
        .chat_messages(&fixture.service.identity, &updated.id)
        .await
        .unwrap();
    assert_eq!(rows.len() as u64, MESSAGES + 1);
    assert!(rows.iter().any(|row| row.projection.contains(CHANGE_QUERY)));
    let warm_history_ms = warm.elapsed().as_millis();
    assert!(search(&fixture, CHANGE_QUERY).await);
    let warm_search_ms = warm.elapsed().as_millis();
    assert_eq!(chats.len() as u64, CHATS);
    let report = json!({
        "chats":CHATS,"initial_messages":CHATS * MESSAGES,"dense":true,
        "cold_index_ms":cold_index_ms,"cold_history_ms":cold_history_ms,"cold_search_ms":cold_search_ms,
        "cold_semantic_search_ms":cold_semantic_search_ms,
        "noop_ms":noop_ms,
        "warm_index_ms":warm_index_ms,"warm_history_ms":warm_history_ms,"warm_search_ms":warm_search_ms,
    });
    println!("{report}");
    fixture.cleanup().await;
}
async fn semantic_search(fixture: &Fixture) -> u128 {
    let started = Instant::now();
    let mash_app::core::Response::Search(response) =
        mash_app::core::execute(mash_app::core::Request {
            paths: fixture.paths.clone(),
            operation: mash_app::core::Operation::Search {
                fusion: mash_app::views::config::FusionOverrides::default(),
                ranking: None,
                vector_search: None,
                diagnostics: true,
                query: "How do I reconcile the edited invoice with the import report?".into(),
                intent: Some(mash_app::views::exact::Intent::RelatedDiscussion),
                limit: Some(5),
                offset: 0,
                unit: Some(mash_app::search_results::SearchUnit::Messages),
                filters: Box::default(),
            },
        })
        .await
        .unwrap()
    else {
        panic!("search response");
    };
    assert!(response.shared && response.shared_error.is_none());
    assert!(matches!(
        response.results,
        mash_app::search_results::Results::Messages(ref hits) if !hits.is_empty()
    ));
    started.elapsed().as_millis()
}

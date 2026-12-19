//! A repeatable, lexical-only Codex workload for comparing index passes.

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
        "chats":chat_count,"initial_messages":chat_count * messages_per_chat,
        "cold_index_ms":cold_index_ms,"cold_history_ms":cold_history_ms,"cold_search_ms":cold_search_ms,
        "noop_ms":noop_ms,
        "warm_index_ms":warm_index_ms,"warm_history_ms":warm_history_ms,"warm_search_ms":warm_search_ms,
    });
    println!("{report}");
    fixture.cleanup().await;
}

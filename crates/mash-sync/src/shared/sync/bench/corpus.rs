//! Deterministic provider-shaped benchmark corpus.
use super::{CHATS, MESSAGES_PER_CHAT};
use crate::shared::protocol::{Batch, ChatRecord, Event, MessageRecord};
use std::fmt::Write as _;

/// Deterministic but varied text; identical bodies would let zstd collapse the
/// whole batch and overstate compression gains.
#[expect(
    clippy::too_many_lines,
    reason = "the word and path tables are the corpus definition"
)]
fn body(seed: u64, tokens: usize) -> String {
    const WORDS: &[&str] = &[
        "canonical",
        "publication",
        "checkpoint",
        "resume",
        "conversation",
        "embedding",
        "revision",
        "transaction",
        "silver",
        "views",
        "journal",
        "operation",
        "schema",
        "vector",
        "fingerprint",
        "manifest",
        "durable",
        "bounded",
        "compression",
        "acknowledgement",
        "server",
        "client",
        "socket",
        "frame",
        "protobuf",
        "zstd",
        "handshake",
        "credit",
        "sequence",
        "digest",
        "receipt",
        "catalog",
        "spool",
        "chunk",
        "deadline",
        "capacity",
        "admission",
        "watcher",
        "session",
        "attachment",
        "tombstone",
        "certificate",
        "native",
        "projection",
        "reranking",
        "sparse",
        "dense",
        "qdrant",
        "sqlite",
        "fts",
        "provider",
        "ordinal",
        "generation",
        "context",
        "refactor",
        "diagnose",
        "regression",
        "validation",
        "benchmark",
        "latency",
        "bandwidth",
        "stream",
    ];
    const PATHS: &[&str] = &[
        "crates/mash-sync/src/shared/sync/wire.rs",
        "crates/mash-sync/src/shared/sync/catalog.rs",
        "app/shared/server/sync.rs",
        "crates/mash-sync/src/shared/silver_store/apply.rs",
        "protocol/SyncTransfer.tla",
        "crates/mash-sync/src/shared/publication.rs",
        "crates/mash-query/src/lib.rs",
        "crates/mash-storage/src/storage/silver.sql",
    ];
    let mut state = seed | 1;
    let mut text = String::with_capacity(tokens * 8);
    for index in 0..tokens {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let mut next = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            state
        };
        match next() % 32 {
            0 => {
                let _ = write!(text, "`{}`", PATHS[(next() as usize) % PATHS.len()]);
            }
            1 => {
                let _ = write!(text, "{:#010x}", next());
            }
            2 => {
                let _ = write!(text, "v{}.{}.{}", next() % 9, next() % 9, next() % 20);
            }
            _ => text.push_str(WORDS[(next() as usize) % WORDS.len()]),
        }
        if index % 14 == 13 {
            text.push('\n');
        } else {
            text.push(' ');
        }
    }
    text
}

fn vector(seed: u64) -> Vec<f64> {
    let mut state = seed | 1;
    (0..384)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 40) as f64) / ((1u64 << 24) as f64) - 0.5
        })
        .collect()
}

pub(super) fn corpus() -> Vec<Event> {
    let mut chats = Vec::with_capacity(CHATS);
    let mut messages = Vec::with_capacity(CHATS * MESSAGES_PER_CHAT);
    for chat in 0..CHATS {
        let id = format!("conversation-{chat:03}");
        chats.push(ChatRecord {
            enrichment: None,
            id: id.clone(),
            provider: crate::provider::Provider::Codex,
            title: Some(format!("Refactor slice {chat}")),
            project: Some("/work/mash".into()),
            repository: Some("repo://mash".into()),
            created_at: Some(1_760_000_000 + chat as i64),
            updated_at: Some(1_760_100_000 + chat as i64),
            subagent: None,
        });
        for ordinal in 0..MESSAGES_PER_CHAT {
            let agent = ordinal % 3 != 0;
            let seed = (chat as u64) << 32 | ordinal as u64;
            let tokens = 90 + (seed as usize * 37) % 150;
            let text = body(seed, tokens);
            messages.push(MessageRecord {
                attachments: if ordinal == 3 {
                    vec![crate::attachments::Metadata {
                        id: format!("attachment-{chat}-{ordinal}"),
                        name: "patch.diff".into(),
                        media_type: "text/x-diff".into(),
                        availability: crate::attachments::Availability::Retained,
                        bytes: Some(4096),
                        digest: Some("a".repeat(64)),
                        redacted: false,
                    }]
                } else {
                    Vec::new()
                },
                id: format!("message-{chat:03}-{ordinal:02}"),
                chat_id: id.clone(),
                ordinal: ordinal as i64,
                context: crate::message_context::MessageContext::Linear,
                role: if agent {
                    crate::role::Role::Assistant
                } else {
                    crate::role::Role::User
                },
                content: text.clone(),
                projection: text,
                created_at: Some(1_760_000_000 + chat as i64 + ordinal as i64),
                generation: agent.then(|| crate::semantic::SHARED_EMBEDDING_GENERATION.into()),
                vector: agent.then(|| vector(seed ^ 0x0005_deec_e66d)),
                tools: if agent && ordinal % 5 == 1 {
                    crate::tools::Activity {
                        model: None,
                        tool_calls: vec![crate::tools::ToolCall {
                            execution: None,
                            name: Some("shell".into()),
                            call_id: Some(format!("call-{chat}-{ordinal}")),
                            input: Some(serde_json::json!({
                                "command": format!(
                                    "cargo test --lib shared::sync::case_{chat}_{ordinal}"
                                ),
                                "workdir": "/home/james/scratch/mash",
                                "timeout_ms": 1000 + ordinal * 250
                            })),
                        }],
                        tool_results: vec![crate::tools::ToolResult {
                            execution: None,
                            call_id: Some(format!("call-{chat}-{ordinal}")),
                            is_error: Some(false),
                        }],
                    }
                } else {
                    crate::tools::Activity::default()
                },
            });
        }
    }
    vec![
        Event::Batch(Batch::Chats { records: chats }),
        Event::Batch(Batch::Messages { records: messages }),
    ]
}

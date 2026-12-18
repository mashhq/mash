//! Publicly invented full-length dialogue, never derived from user history.
use mash_ingest::{Chat, NormalizedMessage};
use mash_model::{message_origin::MessageOrigin, role::Role};

const FAMILIES: [&str; 10] = [
    "postgres migration database transaction schema",
    "svelte dashboard component browser accessibility",
    "rust compiler lifetime borrow trait generic",
    "docker container deployment network volume",
    "python notebook dataframe statistical experiment",
    "typescript frontend package module validation",
    "git branch commit merge repository revision",
    "search embedding vector retrieval relevance",
    "linux kernel filesystem memory scheduling",
    "documentation guide tutorial explanation example",
];

fn text(subject: &str, index: usize, length: usize) -> String {
    let sentence = format!(
        "Synthetic example {index}: investigate {subject} with deterministic checks and explain the result. "
    );
    sentence.repeat(length.div_ceil(sentence.len()))[..length].to_owned()
}

pub(super) fn chat(index: usize) -> Chat {
    let id = format!("calibration-{index:02}");
    let messages: Vec<_> = (0_usize..50)
        .map(|ordinal| {
            let length = if ordinal % 2 == 0 { 1024 } else { 1023 };
            NormalizedMessage {
                source: None,
                id: format!("{id}-message-{ordinal:03}"),
                ordinal: ordinal.try_into().unwrap(),
                context: mash_model::message_context::MessageContext::default(),
                role: if ordinal % 2 == 0 {
                    Role::User
                } else {
                    Role::Assistant
                },
                content: text(
                    FAMILIES[index % FAMILIES.len()],
                    index * 50 + ordinal,
                    length,
                ),
                dialogue_text: None,
                created_at: Some(1_700_000_000_000 + i64::try_from(ordinal).unwrap() * 1000),
                attachments: Vec::new(),
                tools: mash_model::tools::Activity::default(),
                origin: MessageOrigin::Person,
            }
        })
        .collect();
    Chat {
        id: id.clone(),
        provider: mash_model::provider::Provider::Codex,
        source: mash_ingest::SourceIdentity::file(id),
        claude_lineage: None,
        origin: mash_ingest::subagent::Origin::default(),
        title_origin: None,
        timestamp_origins: None,
        project: None,
        repository: None,
        title: Some(if index == 0 {
            [
                "Synthetic token ghp_",
                "abcdefghijklmnopqrstuvwxyz0123456789",
            ]
            .concat()
        } else {
            format!("Synthetic {}", FAMILIES[index % 10])
        }),
        created_at: None,
        updated_at: None,
        messages: messages.into(),
    }
}

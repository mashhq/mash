//! Invented full-length dialogue, never derived from user history.
use mash_ingest::{Chat, NormalizedMessage};
use mash_model::{message_origin::MessageOrigin, role::Role};

pub(super) const START: i64 = 1_700_000_000_000;

pub(super) fn chat(index: usize) -> Chat {
    let id = format!("scaled-{index:02}");
    let subject = if index < 20 {
        "postgres migration database transaction schema"
    } else {
        "browser component accessibility frontend stylesheet"
    };
    let messages = (0_usize..50)
        .map(|ordinal| {
            let length: usize = if ordinal % 2 == 0 { 1024 } else { 1023 };
            let sentence = format!(
                "Synthetic example {index} {ordinal}: investigate {subject} with deterministic checks and explain the result. "
            );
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
                content: sentence.repeat(length.div_ceil(sentence.len()))[..length]
                    .to_owned(),
                dialogue_text: None,
                created_at: Some(START + i64::try_from(ordinal).unwrap() * 1000),
                attachments: Vec::new(),
                tools: mash_model::tools::Activity::default(),
                origin: MessageOrigin::Person,
            }
        })
        .collect::<Vec<_>>();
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
        title: Some(format!("Synthetic {subject}")),
        created_at: None,
        updated_at: None,
        messages: messages.into(),
    }
}

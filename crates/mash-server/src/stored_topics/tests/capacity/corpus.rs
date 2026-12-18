//! Invented text and identities; only aggregate size distributions are inputs.
use mash_ingest::{Chat, NormalizedMessage};
use mash_model::{message_origin::MessageOrigin, role::Role};

pub(super) const START: i64 = 1_700_000_000_000;

pub(super) fn fanout(global: usize, turns: usize) -> usize {
    // Aggregate 2026-12-18T06:39:50Z buckets: 19,423 projected turns,
    // 128,484 messages. This preserves bucket totals/means, not private shapes.
    let rank = global * 19_423 / turns;
    match rank {
        0..1212 => 1,
        1212..8183 => 2,
        8183..14617 => 3 + usize::from(rank - 8183 < 1858),
        14617..17181 => 6 + usize::from(rank - 14617 < 186),
        17181..18420 => 11 + usize::from(rank - 17181 < 625),
        18420..18990 => 22 + usize::from(rank - 18420 < 256),
        _ => 114 + usize::from(rank - 18990 < 188),
    }
}

pub(super) fn chat(index: usize, chats: usize, turns: usize) -> Chat {
    let id = format!("capacity-{index:04}");
    let mut messages = Vec::new();
    for global in (index..turns).step_by(chats) {
        let count = fanout(global, turns);
        // Current snapshot joins with one newline byte. Match
        // ~1300 prepared bytes/turn from the earlier historical byte receipt.
        let text_bytes = 1300 - (count - 1);
        for part in 0..count {
            let length = text_bytes / count + usize::from(part < text_bytes % count);
            let sentence = format!(
                "family{} synthetic database browser transaction example ",
                index % 8
            );
            messages.push(NormalizedMessage {
                source: None,
                id: format!("m{global:016}{part:07}"),
                ordinal: messages.len().try_into().unwrap(),
                // Explicit native roots preserve the one-message bucket;
                // linear consecutive user prompts would belong to one turn.
                context: if part == 0 {
                    mash_model::message_context::MessageContext::Root
                } else {
                    mash_model::message_context::MessageContext::Linear
                },
                role: if part == 0 {
                    Role::User
                } else {
                    Role::Assistant
                },
                content: sentence.repeat(length.div_ceil(sentence.len()))[..length].to_owned(),
                dialogue_text: None,
                created_at: Some(START + i64::try_from(global * 1000 + part).unwrap()),
                attachments: Vec::new(),
                tools: mash_model::tools::Activity::default(),
                origin: MessageOrigin::Person,
            });
        }
    }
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
        title: Some(format!("Synthetic family{}", index % 8)),
        created_at: None,
        updated_at: None,
        messages: messages.into(),
    }
}

#[test]
fn stored_topics_capacity_corpus_preserves_real_turn_boundaries() {
    let turns = 320;
    let chats = 8;
    let mut total_messages = 0;
    for index in 0..chats {
        let chat = chat(index, chats, turns);
        let messages: Vec<_> = chat
            .messages
            .rows()
            .unwrap()
            .map(|message| message.unwrap().into_owned())
            .collect();
        let sources: Vec<_> = messages
            .iter()
            .map(|message| mash_ingest::turns::Source {
                id: &message.id,
                ordinal: message.ordinal,
                role: &message.role,
                projection: &message.content,
                context_parent: message.context.parent().map(|_| -1),
            })
            .collect();
        let derived = mash_ingest::turns::extract(&chat.id, &sources);
        assert_eq!(derived.len(), turns / chats);
        for (turn, global) in derived.iter().zip((index..turns).step_by(chats)) {
            let members: Vec<_> = turn.members().map(|position| &messages[position]).collect();
            assert_eq!(members.len(), fanout(global, turns));
            assert!(
                members
                    .iter()
                    .all(|message| message.id[1..17].parse::<usize>().unwrap() == global)
            );
            assert_eq!(
                members
                    .iter()
                    .map(|message| message.content.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
                    .len(),
                1300
            );
            total_messages += members.len();
        }
    }
    assert!(total_messages > turns * 6);
}

//! Facts, citations and freshness read exactly this same period dialogue.
use super::{Result, Work, footprint, period::Resolved, prepare};
use jiff::civil::DateTime;
use mash_model::role::Role;
use mash_protocol::analytics::{Chat, Dataset, Message};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub(super) type ChatKey<'a> = (&'a str, &'a str);
pub(super) type MessageKey<'a> = (&'a str, &'a str, &'a str);
pub(super) struct Dialogue<'a> {
    pub row: &'a Message,
    pub content: &'a str,
}
pub(super) struct Prompt<'a> {
    pub message: Dialogue<'a>,
    pub text: String,
    pub local: DateTime,
}
pub(super) struct PeriodHistory<'a> {
    retained: usize,
    pub dataset: &'a Dataset,
    pub period: &'a Resolved,
    pub chats: BTreeMap<ChatKey<'a>, &'a Chat>,
    pub nodes: BTreeMap<&'a str, &'a str>,
    pub prompts: Vec<Prompt<'a>>,
    pub messages: BTreeMap<MessageKey<'a>, Dialogue<'a>>,
    pub subagent_chats_excluded: usize,
    pub undated_messages: usize,
}

pub(super) fn read<'a>(
    data: &'a Dataset,
    period: &'a Resolved,
    exclude_subagents: bool,
    work: &Work<'_>,
) -> Result<PeriodHistory<'a>> {
    let retained = footprint::admit(data, period, work)?;
    prepare::identity::validate(data, work)?;
    let mut chats = BTreeMap::new();
    let mut nodes = BTreeMap::new();
    for source in &data.sources {
        work.check()?;
        nodes.insert(source.id.as_str(), source.node.as_str());
    }
    for chat in &data.chats {
        work.check()?;
        chats.insert((chat.source_id.as_str(), chat.id.as_str()), chat);
    }
    // The map orders ordinals without an uninterrupted sort over arbitrary data.
    let mut ordered = BTreeMap::new();
    for row in &data.messages {
        work.check()?;
        ordered.insert((&row.source_id, &row.chat_id, row.ordinal), row);
    }
    let mut history = PeriodHistory {
        retained,
        dataset: data,
        period,
        chats: BTreeMap::new(),
        nodes,
        prompts: Vec::new(),
        messages: BTreeMap::new(),
        subagent_chats_excluded: 0,
        undated_messages: 0,
    };
    let mut subagents = BTreeSet::new();
    for row in ordered.into_values() {
        work.check()?;
        if !matches!(row.role, Role::User | Role::Assistant) || !row.origin.is_person() {
            continue;
        }
        let Some(created) = row.created_at else {
            history.undated_messages += 1;
            continue;
        };
        if created < period.bounds_ms.0 || created >= period.bounds_ms.1 {
            continue;
        }
        let chat_key = (row.source_id.as_str(), row.chat_id.as_str());
        if exclude_subagents && chats[&chat_key].is_subagent {
            subagents.insert(chat_key);
            continue;
        }
        let content = row.dialogue_text.as_deref().unwrap_or(&row.content);
        let mut blank = true;
        for (index, ch) in content.chars().enumerate() {
            if index % 1024 == 0 {
                work.check()?;
            }
            if !prepare::python::space(ch) {
                blank = false;
                break;
            }
        }
        if blank {
            continue;
        }
        history.messages.insert(
            (chat_key.0, chat_key.1, row.id.as_str()),
            Dialogue { row, content },
        );
        if row.role != Role::User {
            continue;
        }
        let (cleaned, _) = prepare::notices::remove(content, work)?;
        let cleaned = cleaned.trim_matches(prepare::python::space);
        if cleaned.is_empty() {
            continue;
        }
        history.prompts.push(Prompt {
            message: Dialogue { row, content },
            text: cleaned.to_owned(),
            local: period.local(created)?,
        });
        history.chats.insert(chat_key, chats[&chat_key]);
    }
    // Assistant-only chats and bare interruption-only chats are not citable.
    let mut selected = BTreeMap::new();
    for (key, message) in history.messages {
        work.check()?;
        if history.chats.contains_key(&(key.0, key.1)) {
            selected.insert(key, message);
        }
    }
    history.messages = selected;
    history.subagent_chats_excluded = subagents.len();
    Ok(history)
}

impl<'a> PeriodHistory<'a> {
    /// Conservative live bound, including actual input capacities and reusable
    /// scratch headroom. Consumers reserve this alongside their own allocations.
    pub fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        work.check()?;
        Ok(self.retained)
    }
    pub fn prompts_by_chat(
        &self,
        work: &Work<'_>,
    ) -> Result<BTreeMap<ChatKey<'a>, Vec<&Prompt<'a>>>> {
        let mut grouped: BTreeMap<_, Vec<_>> =
            self.chats.keys().map(|key| (*key, Vec::new())).collect();
        for prompt in &self.prompts {
            work.check()?;
            let row = prompt.message.row;
            grouped
                .entry((row.source_id.as_str(), row.chat_id.as_str()))
                .or_default()
                .push(prompt);
        }
        Ok(grouped)
    }

    pub fn fingerprint(&self, work: &Work<'_>) -> Result<String> {
        work.allocation(self.retained)?;
        let mut digest = Sha256::new();
        for ((source, id), chat) in &self.chats {
            work.check()?;
            super::hash_json(
                &mut digest,
                &(source, id, &chat.project_key, &chat.project_name),
                work,
            )?;
        }
        for ((source, chat, id), message) in &self.messages {
            work.check()?;
            let mut content = Sha256::new();
            for bytes in message.content.as_bytes().chunks(4096) {
                work.check()?;
                content.update(bytes);
            }
            super::hash_json(
                &mut digest,
                &(
                    source,
                    chat,
                    id,
                    &message.row.role,
                    super::hex(&content.finalize()),
                ),
                work,
            )?;
        }
        Ok(super::hex(&digest.finalize()))
    }
}

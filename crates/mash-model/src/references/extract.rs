use super::{Kind, Reference, Relation, dialogue, files, tool};
use crate::{provider::Provider, tools::Activity};
use std::collections::{BTreeSet, HashMap};

pub struct Chat<'a> {
    pub provider: Provider,
    pub repository: Option<&'a str>,
    pub folder: Option<&'a str>,
    pub main_folder: Option<&'a str>,
}

pub struct Message<'a> {
    pub id: &'a str,
    /// Canonical dialogue projection, never a tool result's text.
    pub dialogue: &'a str,
    pub content: &'a str,
    pub tools: &'a Activity,
}

pub(super) struct Sink<'a> {
    pub chat: &'a Chat<'a>,
    pub repository: Option<&'a str>,
    pub message: &'a str,
    pub rows: &'a mut BTreeSet<Reference>,
}

impl Sink<'_> {
    pub fn add(&mut self, kind: Kind, repository: &str, key: &str, relation: Relation) {
        if key.len() > 2048 || key.contains(char::is_control) {
            return;
        }
        // References always mask, even when output masking is disabled. A key
        // containing a credential or private span is omitted, never searchable.
        if [repository, key].iter().any(|text| {
            crate::redaction::Policy::ON.text(text) != *text
                || crate::redaction::private(text) != *text
        }) {
            return;
        }
        self.rows.insert(Reference {
            message_id: self.message.into(),
            kind,
            repository: repository.into(),
            key: key.into(),
            relation,
        });
    }
    pub fn local(&mut self, kind: Kind, key: &str, relation: Relation) {
        if let Some(repository) = self.repository {
            self.add(kind, repository, key, relation);
        }
    }
    pub fn file(&mut self, raw: &str, cwd: Option<&str>, relation: Relation) {
        if let Some(path) = files::path(self.chat, raw, cwd) {
            self.local(Kind::File, &path, relation);
        }
    }
}

/// Stable set semantics: repeating a message or extraction never adds a row.
pub fn extract(chat: &Chat<'_>, messages: &[Message<'_>]) -> Vec<Reference> {
    let repository = chat
        .repository
        .and_then(crate::project::address)
        .or_else(|| {
            chat.main_folder
                .or(chat.folder)
                .and_then(crate::project::folder)
        });
    let mut calls = HashMap::new();
    for message in messages {
        for call in &message.tools.tool_calls {
            if let Some(id) = &call.call_id {
                calls
                    .entry(id.as_str())
                    .and_modify(|value| *value = None)
                    .or_insert(Some(call));
            }
        }
    }
    let mut rows = BTreeSet::new();
    for message in messages {
        let mut sink = Sink {
            chat,
            repository: repository.as_deref(),
            message: message.id,
            rows: &mut rows,
        };
        dialogue::extract(&crate::redaction::private(message.dialogue), &mut sink);
        for call in &message.tools.tool_calls {
            tool::call(call, &mut sink);
        }
        // A combined output body cannot attribute its identifiers to one of
        // several results. Leave that ambiguity out rather than cross-pair it.
        if let [result] = message.tools.tool_results.as_slice()
            && result.is_error != Some(true)
            && let Some(Some(call)) = result.call_id.as_deref().and_then(|id| calls.get(id))
        {
            tool::result(call, &crate::redaction::private(message.content), &mut sink);
        }
        if chat.provider == Provider::Codex
            && message.dialogue.is_empty()
            && message.tools.tool_calls.len() == 1
        {
            tool::codex(&crate::redaction::private(message.content), &mut sink);
        }
    }
    rows.into_iter().collect()
}

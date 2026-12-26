//! Grok Build session stores. The agent host keeps one SQLite file per
//! session, `sessions/<id>/session.sqlite`, whose root and messages use the
//! Cursor Agent encodings inside a content-addressed key-value table.
use super::{modified_ms, proto, text, unique};
use crate::{
    AppError, Chat, HistorySource, NormalizedMessage, ParsedFile, SourceIdentity,
    message_context::MessageContext, provider::Provider, records, role::Role, source::Dependency,
};
use std::{collections::HashMap, path::Path};

pub mod models;
mod store;
use store::Store;
pub(super) use store::has_manifest;

fn invalid(message: &str) -> AppError {
    AppError::configuration(format!("Grok Build: {message}"))
}

/// The session a store holds. A file that is not a Grok Build store holds
/// none.
pub fn discover(path: &Path) -> Result<Vec<HistorySource>, AppError> {
    if super::format(path)? != super::Format::Grok {
        return Ok(Vec::new());
    }
    let manifest = Store::open(path)?.manifest()?;
    // The title lives beside the store and changes without it.
    let meta = path.with_file_name(models::Meta::FILE);
    Ok(vec![HistorySource {
        content: None,
        identity: SourceIdentity {
            path: path.into(),
            session: Some(manifest.session_id),
        },
        activity_ns: None,
        estimated_bytes: None,
        dependencies: vec![Dependency::Optional(meta)],
    }])
}

#[derive(Default)]
struct Messages {
    items: Vec<NormalizedMessage>,
    occurrences: HashMap<String, u64>,
    bytes: usize,
    /// The folder the agent ran in, as its injected context states it.
    working_directory: Option<String>,
}

impl Messages {
    /// What the root's turn field means in this store is unverified, so no
    /// turn evidence is read: every message is shown as its text reads,
    /// except the summaries the provider marks.
    fn push(&mut self, store: &mut Store, id: &[u8], session: &str) -> Result<(), AppError> {
        let message: super::models::Message = records::decode(&store.blob(id)?)?;
        if self.working_directory.is_none() && message.role == Role::User {
            self.working_directory = text::working_directory(&message);
        }
        let hidden = message.summary();
        for entry in text::entries(&message) {
            let mut text = entry.text;
            if hidden {
                text.projection.clear();
            }
            if text.canonical.trim().is_empty() {
                continue;
            }
            self.bytes = self
                .bytes
                .saturating_add(text.canonical.capacity())
                .saturating_add(text.projection.capacity())
                .saturating_add(entry.tools.retained_size())
                .saturating_add(512);
            if self.bytes > 32 * 1024 * 1024 || self.items.len() == 65_536 {
                return Err(invalid(
                    "normalized history exceeds the retained replay limit",
                ));
            }
            let fingerprint =
                crate::parsers::stable_id("turn", &[entry.role.as_str(), &text.canonical]);
            let occurrence = self.occurrences.entry(fingerprint.clone()).or_default();
            let message_id = crate::parsers::stable_id(
                "message",
                &[
                    Provider::Grok.as_str(),
                    session,
                    &fingerprint,
                    &occurrence.to_string(),
                ],
            );
            *occurrence += 1;
            self.items.push(NormalizedMessage {
                source: None,
                attachments: Vec::new(),
                id: message_id,
                ordinal: i64::try_from(self.items.len())
                    .map_err(|_| invalid("too many messages"))?,
                context: MessageContext::Linear,
                role: entry.role,
                content: text.canonical,
                dialogue_text: Some(text.projection),
                created_at: None,
                tools: entry.tools,
                origin: crate::MessageOrigin::Person,
            });
        }
        Ok(())
    }
}

pub fn parse(source: &SourceIdentity) -> Result<ParsedFile, AppError> {
    let mut store = Store::open(&source.path)?;
    let manifest = store.manifest()?;
    let session = manifest.session_id.as_str();
    if source.session.as_deref() != Some(session) {
        return Err(invalid("source and native session identities disagree"));
    }
    // A session that has not been given a root yet has no messages.
    let root = match manifest.latest_root_blob_id_hex.as_deref().map(str::trim) {
        None | Some("") => proto::Root::default(),
        Some(id) => {
            let id = hex::decode(id).map_err(|_| invalid("invalid root identity"))?;
            store.root(&id)?
        }
    };
    let mut messages = Messages::default();
    for id in &root.messages {
        messages.push(&mut store, id, session)?;
    }
    let meta = models::Meta::beside(&source.path, session).unwrap_or_default();
    let created_at = Some(manifest.created_at_ms);
    // The store keeps no message times. The host's own record of the last
    // update is the best account, then the store's last write.
    let updated_at = meta
        .updated_at_ms
        .filter(|ms| *ms >= 0)
        .or_else(|| modified_ms(&source.path))
        .max(created_at);
    let project = unique(
        root.workspaces
            .iter()
            .filter_map(|uri| crate::platform::file_uri_path(uri)),
    )
    .or_else(|| {
        unique(
            meta.workspace_paths
                .iter()
                .flatten()
                .filter(|path| !path.trim().is_empty())
                .cloned(),
        )
    })
    .or_else(|| messages.working_directory.take());
    let title = meta
        .title
        .as_deref()
        .and_then(crate::dialogue::title)
        .or_else(|| {
            messages
                .items
                .iter()
                .filter(|m| m.role == Role::User)
                .find_map(|m| {
                    crate::dialogue::title(m.dialogue_text.as_deref().unwrap_or_default())
                })
        });
    Ok(ParsedFile {
        chat: Some(Chat {
            id: crate::parsers::stable_id("session", &[Provider::Grok.as_str(), session]),
            provider: Provider::Grok,
            title_origin: None,
            timestamp_origins: None,
            claude_lineage: None,
            origin: crate::subagent::Origin::of(None),
            source: source.clone(),
            project,
            repository: None,
            title,
            created_at,
            updated_at,
            messages: crate::messages::Messages::stage(messages.items)?,
        }),
        malformed_records: 0,
        first_record_issue: None,
    })
}

#[cfg(test)]
mod tests;

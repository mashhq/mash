//! A chat's chapters, found when they are read. Turns live in PostgreSQL and
//! message vectors in Qdrant, so the service joins them here instead of
//! deriving chapters with the turns: a chat's vectors arrive after its
//! history commits, and a derivation stored beside the turns would be stale
//! until then. Finding them takes one read of each and no model. What was
//! found is kept in memory, keyed by the chat's fingerprint (which changes
//! with any of its messages), the model generation and whether the chat's
//! vectors were current, so an answer is never stale; the chapters are not
//! stored, and `forget` drops the chat's entry. Only the names Mashy wrote
//! for them on request are stored (`chapter_names`).
use super::{Identity, Store};
use crate::AppError;
use crate::chapters::{self as rules, Boundary, Message, Unit};
use crate::shared::protocol::chapters::{
    Chapter, ChapterBasis, ChapterBoundary, ChapterUnit, Chapters, ChatChapters,
};
use crate::views::qdrant::NodeViews;
use std::collections::{HashMap, VecDeque};

/// Chats whose chapters stay in memory.
const CACHED_CHATS: usize = 256;

const PAUSES_ONLY: &str = "These chapters come from long pauses alone: this chat's search vectors are not current yet (the search index is behind it, or holds no vectors). `mash status` shows the search index.";

/// Group, machine and chat.
pub(super) type Key = (String, String, String);

/// What the chapters were found from.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Stamp {
    pub(super) fingerprint: String,
    pub(super) generation: String,
    pub(super) vectors: bool,
}

/// Recently found chapters, oldest first out.
#[derive(Default)]
pub(super) struct Cache(std::sync::Mutex<Entries>);

/// Each chat's chapters with what they were found from, and the chats in the
/// order they were added.
type Entries = (HashMap<Key, (Stamp, ChatChapters)>, VecDeque<Key>);

impl Cache {
    /// A chat's chapters as found from exactly `stamp`, if still held.
    pub(super) fn get(&self, key: &Key, stamp: &Stamp) -> Option<ChatChapters> {
        let entries = self.0.lock().ok()?;
        entries
            .0
            .get(key)
            .filter(|(found, _)| found == stamp)
            .map(|(_, chapters)| chapters.clone())
    }

    fn put(&self, key: Key, stamp: Stamp, chapters: ChatChapters) {
        let Ok(mut entries) = self.0.lock() else {
            return;
        };
        let (found, order) = &mut *entries;
        if found.insert(key.clone(), (stamp, chapters)).is_none() {
            order.push_back(key);
        }
        while order.len() > CACHED_CHATS {
            if let Some(oldest) = order.pop_front() {
                found.remove(&oldest);
            }
        }
    }

    /// Drop one chat's chapters, as forgetting it does.
    pub(super) fn forget(&self, group: &str, node: &str, chat: &str) {
        if let Ok(mut entries) = self.0.lock() {
            let key = (group.to_owned(), node.to_owned(), chat.to_owned());
            let (found, order) = &mut *entries;
            found.remove(&key);
            order.retain(|kept| *kept != key);
        }
    }
}

impl Store {
    /// One chat's chapters, with the summary and names kept for them.
    pub async fn chapters(
        &self,
        identity: &Identity,
        input: Chapters,
    ) -> Result<ChatChapters, AppError> {
        let (scope, _, mut found) = self.found_chapters(identity, &input).await?;
        let stored = self.history.chapter_names(&scope, &input.chat_id).await?;
        super::chapter_names::attach(&mut found, stored, self.responses);
        Ok(found)
    }

    /// One chat's chapters as found now, with the machine they were read
    /// for and the chat's fingerprint then.
    pub(super) async fn found_chapters(
        &self,
        identity: &Identity,
        input: &Chapters,
    ) -> Result<(Identity, String, ChatChapters), AppError> {
        crate::shared::validation::valid_id(&input.node_id)?;
        let missing = || {
            AppError::not_found(format!(
                "machine {:?} has no chat with ID {:?}",
                input.node_id, input.chat_id
            ))
        };
        if !self.nodes(&identity.group_id).contains(&input.node_id) {
            return Err(missing());
        }
        let scope = Identity {
            node_id: input.node_id.clone(),
            ..identity.clone()
        };
        let source = self
            .history
            .chapter_source(&scope, &input.chat_id)
            .await?
            .ok_or_else(missing)?;
        let stamp = Stamp {
            vectors: self
                .current_vectors(&scope, &input.chat_id, &source.fingerprint)
                .await,
            fingerprint: source.fingerprint,
            generation: scope.generation.clone(),
        };
        let key = (
            scope.group_id.clone(),
            scope.node_id.clone(),
            input.chat_id.clone(),
        );
        let fingerprint = stamp.fingerprint.clone();
        if let Some(found) = self.chapters.get(&key, &stamp) {
            return Ok((scope, fingerprint, found));
        }
        let mut messages = source.messages;
        let mut vectors = false;
        if stamp.vectors {
            let dialogue = messages
                .iter()
                .filter(|message| message.dialogue)
                .map(|message| message.id.clone())
                .collect::<Vec<_>>();
            let mut stored = self.views.message_vectors(&scope, &dialogue).await?;
            for message in &mut messages {
                message.vector = stored.remove(&message.id);
            }
            vectors = messages.iter().any(|message| message.vector.is_some());
        }
        let responses = self.responses;
        let chat = input.chat_id.clone();
        let found =
            crate::blocking(move || Ok(outline(chat, &messages, vectors, responses))).await?;
        self.chapters.put(key, stamp, found.clone());
        Ok((scope, fingerprint, found))
    }

    /// Whether the index holds this chat's vectors from the current model,
    /// for exactly its stored revision. An index that cannot be read counts
    /// as not current: chapters then come from pauses alone.
    async fn current_vectors(&self, scope: &Identity, chat: &str, fingerprint: &str) -> bool {
        let Ok(Some(views)) = self.views.node_views(scope).await else {
            return false;
        };
        self.vectors_in(&views, scope, chat, fingerprint)
    }

    /// Whether `views` hold this chat's vectors from the current model, for
    /// exactly its stored revision.
    pub(super) fn vectors_in(
        &self,
        views: &NodeViews,
        scope: &Identity,
        chat: &str,
        fingerprint: &str,
    ) -> bool {
        views.compatible(&self.views, scope)
            && views
                .projections
                .get(chat)
                .is_some_and(|evidence| evidence.fingerprint == fingerprint && evidence.complete)
    }

    /// Drop a forgotten chat's chapters.
    pub(super) fn forget_chapters(&self, identity: &Identity, chat: &str) {
        self.chapters
            .forget(&identity.group_id, &identity.node_id, chat);
    }
}

/// The service's answer for `messages`, with each opening request masked.
fn outline(
    chat_id: String,
    messages: &[Message],
    vectors: bool,
    responses: crate::redaction::Policy,
) -> ChatChapters {
    let found = rules::detect(messages);
    let basis = if vectors {
        ChapterBasis::Similarity
    } else {
        ChapterBasis::Pauses
    };
    let chapters = found
        .chapters
        .iter()
        .map(|span| {
            let held = &messages[span.first..=span.last];
            Chapter {
                message_id: messages[span.first].id.clone(),
                first_ordinal: messages[span.first].ordinal,
                last_ordinal: messages[span.last].ordinal,
                messages: u64::try_from(held.len()).unwrap_or(u64::MAX),
                turns: span.turns.and_then(|turns| u64::try_from(turns).ok()),
                started_at: held.iter().find_map(|message| message.created_at),
                boundary: match span.boundary {
                    Boundary::Start => ChapterBoundary::Start,
                    Boundary::Pause => ChapterBoundary::Pause,
                    Boundary::Shift => ChapterBoundary::Shift,
                },
                opening: span.opening.and_then(|index| {
                    rules::quote(&messages[index].text, |text| responses.text(text))
                }),
                title: None,
                description: None,
            }
        })
        .collect();
    ChatChapters {
        chat_id,
        unit: match found.unit {
            Unit::Turns => ChapterUnit::Turns,
            Unit::Messages => ChapterUnit::Messages,
        },
        basis,
        notice: (found.eligible && !vectors).then(|| PAUSES_ONLY.to_owned()),
        summary: None,
        chapters,
    }
}

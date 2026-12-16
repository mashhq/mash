//! The chapter each search hit falls in, taken only from chapters the
//! service already holds in memory for the chat as it is now: search never
//! finds chapters, so it costs a lookup per chat and one read of the names
//! kept for the chats that had them. A hit whose chat's chapters were not
//! read recently, or were read from another revision, model or state of its
//! vectors, carries none.
use super::chapters::Stamp;
use super::{Identity, Store};
use crate::AppError;
use crate::search_results::MatchChapter;
use crate::shared::protocol::chapters::ChatChapters;
use crate::views::qdrant::NodeViews;
use std::collections::HashMap;

/// A hydrated hit to place: its message, chat, position in the chat and the
/// chat's fingerprint in the same snapshot.
pub(super) struct Placed {
    pub(super) message: String,
    pub(super) chat: String,
    pub(super) ordinal: i64,
    pub(super) fingerprint: String,
}

impl Store {
    /// Each hit's chapter on machine `node`, by message ID.
    pub(super) async fn match_chapters(
        &self,
        identity: &Identity,
        node: &str,
        views: Option<&NodeViews>,
        hits: &[Placed],
    ) -> Result<HashMap<String, MatchChapter>, AppError> {
        let scope = Identity {
            node_id: node.to_owned(),
            ..identity.clone()
        };
        let mut held = HashMap::<&str, ChatChapters>::new();
        for hit in hits {
            if held.contains_key(hit.chat.as_str()) {
                continue;
            }
            let stamp = Stamp {
                fingerprint: hit.fingerprint.clone(),
                generation: scope.generation.clone(),
                vectors: views.is_some_and(|views| {
                    self.vectors_in(views, &scope, &hit.chat, &hit.fingerprint)
                }),
            };
            let key = (
                scope.group_id.clone(),
                scope.node_id.clone(),
                hit.chat.clone(),
            );
            // A chat that never clearly moved on has one chapter or none.
            if let Some(found) = self
                .chapters
                .get(&key, &stamp)
                .filter(|found| found.chapters.len() > 1)
            {
                held.insert(&hit.chat, found);
            }
        }
        if held.is_empty() {
            return Ok(HashMap::new());
        }
        let chats = held
            .keys()
            .map(|chat| (*chat).to_owned())
            .collect::<Vec<_>>();
        let names = self.history.chapter_names_of(&scope, &chats).await?;
        let mut placed = HashMap::new();
        for hit in hits {
            let Some(found) = held.get(hit.chat.as_str()) else {
                continue;
            };
            let Some(index) = found.chapters.iter().position(|chapter| {
                chapter.first_ordinal <= hit.ordinal && hit.ordinal <= chapter.last_ordinal
            }) else {
                continue;
            };
            let chapter = &found.chapters[index];
            let title = names
                .get(&hit.chat)
                .and_then(|names| names.iter().find(|name| name.names(chapter)))
                .map(|name| self.responses.text(&name.title));
            placed.insert(
                hit.message.clone(),
                MatchChapter {
                    number: u64::try_from(index + 1).unwrap_or(u64::MAX),
                    count: u64::try_from(found.chapters.len()).unwrap_or(u64::MAX),
                    message_id: chapter.message_id.clone(),
                    started_at: chapter.started_at,
                    title,
                },
            );
        }
        Ok(placed)
    }
}

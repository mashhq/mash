//! What a search answers with: chats and their matching excerpts, or single
//! messages, and the references that open them.
use super::{ChatMetadata, MatchChapter, lookup};
use crate::storage::SearchHit;
use rmcp::schemars;
use serde::{Deserialize, Serialize};

/// A page of results and the offset of the following page, if any.
pub struct Collected {
    pub results: Results,
    pub next_offset: Option<usize>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum Results {
    Chats(Vec<ChatHit>),
    Messages(Vec<SearchHit>),
}

impl Results {
    /// Reorder newest first; undated results keep their relevance order last.
    /// Search applies this to one page, after paging the relevance order.
    pub fn newest_first(&mut self) {
        use std::cmp::Reverse;
        match self {
            Self::Messages(hits) => hits.sort_by_key(|hit| Reverse(hit.created_at)),
            Self::Chats(chats) => chats.sort_by_key(|chat| {
                Reverse(chat.matches.iter().filter_map(|m| m.created_at).max())
            }),
        }
    }
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ChatHit {
    pub chat_id: String,
    pub provider: crate::provider::Provider,
    pub node_id: Option<String>,
    #[serde(flatten)]
    pub metadata: ChatMetadata,
    pub score: f32,
    /// Up to three distinct matching excerpts, ordered by relevance.
    pub matches: Vec<ChatMatch>,
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ChatMatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lookup: Option<lookup::Lookup>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lexical_match: Option<crate::views::matching::Evidence>,
    pub message_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_id: Option<String>,
    pub node_id: Option<String>,
    pub role: crate::role::Role,
    pub created_at: Option<i64>,
    /// The chapter it falls in, when the service had its chat's chapters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<MatchChapter>,
    pub snippet: String,
    /// Primary message's search projection; excludes display ellipses.
    pub projection_span: ProjectionSpan,
    pub rerank_score: Option<f32>,
    pub fusion_score: f32,
    /// Other indexed copies of this evidence, usable as view anchors.
    pub copies: Vec<MessageReference>,
}

/// Half-open Unicode-scalar character offsets, not bytes or canonical offsets.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct ProjectionSpan {
    pub start_char: usize,
    pub end_char: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
pub struct MessageReference {
    pub message_id: String,
    pub node_id: Option<String>,
}

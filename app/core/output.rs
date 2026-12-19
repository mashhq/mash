//! Typed presentation of completed responses; retrieval and ranking are unchanged.
use super::models::StatusResponse;
use super::{Response, SearchMode, SearchResponse};
use crate::search_results::{
    ChatHit, ChatMatch, ChatMetadata, MatchChapter, MessageReference, Results,
};
use rmcp::schemars;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, rmcp::schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    #[default]
    Compact,
    Extended,
}

/// Characters of one excerpt. Enough to judge a match; `view` has the whole message.
const EXCERPT_CHARS: usize = 400;

mod memory;
pub mod text;

pub fn serialize(
    response: &Response,
    detail: Detail,
) -> Result<serde_json::Value, serde_json::Error> {
    if matches!(detail, Detail::Extended) {
        return serde_json::to_value(response);
    }
    match response {
        Response::Search(value) => serde_json::to_value(Search::from(value)),
        Response::ListChats(value) => serde_json::to_value(List {
            chats: value.chats.iter().map(Chat::from).collect(),
            next_offset: value.next_offset,
            diagnostics: value.diagnostics.as_ref(),
        }),
        Response::Status(value) => serde_json::to_value(Status::from(value.as_ref())),
        Response::Records(value) => serde_json::to_value(memory::Memories::from(value)),
        Response::RecordQueue(value) => serde_json::to_value(memory::NeedsReview::from(value)),
        _ => serde_json::to_value(response),
    }
}

fn metadata(value: &ChatMetadata) -> ChatMetadata {
    let mut value = value.clone();
    value.enrichment = None;
    value
}

#[derive(Serialize)]
struct Message<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    lookup: Option<&'a crate::search_results::lookup::Lookup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lexical_match: Option<&'a crate::views::matching::Evidence>,
    id: &'a str,
    chat_id: &'a str,
    provider: &'a crate::provider::Provider,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn_id: Option<&'a str>,
    node_id: Option<&'a str>,
    role: &'a crate::role::Role,
    created_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chapter: Option<&'a MatchChapter>,
    content: String,
    content_truncated: bool,
    metadata: ChatMetadata,
    #[serde(skip_serializing_if = "<[MessageReference]>::is_empty")]
    copies: &'a [MessageReference],
}

#[derive(Serialize)]
struct Excerpt<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    lookup: Option<&'a crate::search_results::lookup::Lookup>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lexical_match: Option<&'a crate::views::matching::Evidence>,
    message_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn_id: Option<&'a str>,
    node_id: Option<&'a str>,
    role: &'a crate::role::Role,
    created_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chapter: Option<&'a MatchChapter>,
    snippet: String,
    snippet_truncated: bool,
    #[serde(skip_serializing_if = "<[MessageReference]>::is_empty")]
    copies: &'a [MessageReference],
}

impl<'a> From<&'a ChatMatch> for Excerpt<'a> {
    fn from(value: &'a ChatMatch) -> Self {
        Self {
            lookup: value.lookup.as_ref(),
            lexical_match: value.lexical_match.as_ref(),
            message_id: &value.message_id,
            turn_id: value.turn_id.as_deref(),
            node_id: value.node_id.as_deref(),
            role: &value.role,
            created_at: value.created_at,
            chapter: value.chapter.as_ref(),
            // Results were masked under the output policy before they got here.
            snippet: crate::search_results::evidence_window_with(
                &value.snippet,
                "",
                EXCERPT_CHARS,
                crate::redaction::Policy::new(false),
            ),
            snippet_truncated: value.snippet.chars().count() > EXCERPT_CHARS
                || value.projection_span.start_char > 0
                || value.snippet.ends_with('…'),
            copies: &value.copies,
        }
    }
}

#[derive(Serialize)]
#[allow(
    clippy::struct_field_names,
    reason = "chat_id is the public identity field shared with search results"
)]
struct Chat<'a> {
    #[serde(skip_serializing_if = "<[mash_model::references::Reference]>::is_empty")]
    references: &'a [mash_model::references::Reference],
    chat_id: &'a str,
    provider: &'a crate::provider::Provider,
    node_id: Option<&'a str>,
    #[serde(flatten)]
    metadata: ChatMetadata,
    #[serde(skip_serializing_if = "Option::is_none")]
    score: Option<f32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    matches: Vec<Excerpt<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lookup: Option<&'a super::chats::Lookup>,
}

impl<'a> From<&'a super::chats::Row> for Chat<'a> {
    fn from(row: &'a super::chats::Row) -> Self {
        Self {
            references: &row.chat.references,
            chat_id: &row.chat.chat_id,
            provider: &row.chat.provider,
            node_id: Some(&row.chat.node_id),
            metadata: metadata(&row.chat.metadata),
            score: None,
            matches: Vec::new(),
            lookup: row.lookup.as_ref(),
        }
    }
}

impl<'a> From<&'a ChatHit> for Chat<'a> {
    fn from(value: &'a ChatHit) -> Self {
        Self {
            references: &[],
            lookup: None,
            chat_id: &value.chat_id,
            provider: &value.provider,
            node_id: value.node_id.as_deref(),
            metadata: metadata(&value.metadata),
            score: Some(value.score),
            matches: value.matches.iter().map(Excerpt::from).collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum SearchResults<'a> {
    Chats(Vec<Chat<'a>>),
    Messages(Vec<Message<'a>>),
}

#[derive(Serialize)]
struct Search<'a> {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    freshness_warnings: &'a Vec<String>,
    query: &'a str,
    intent: crate::views::exact::Intent,
    realized_mode: &'a SearchMode,
    unit: crate::search_results::SearchUnit,
    results: SearchResults<'a>,
    next_offset: Option<usize>,
    shared: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    shared_error: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shared_context_error: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics: Option<&'a crate::views::diagnostics::Diagnostics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    notice: Option<&'a str>,
}

impl<'a> From<&'a SearchResponse> for Search<'a> {
    fn from(value: &'a SearchResponse) -> Self {
        let results = match &value.results {
            Results::Chats(threads) => {
                SearchResults::Chats(threads.iter().map(Chat::from).collect())
            }
            Results::Messages(messages) => SearchResults::Messages(
                messages
                    .iter()
                    .map(|hit| Message {
                        lookup: hit.lookup.as_ref(),
                        lexical_match: hit.lexical_match.as_ref(),
                        id: &hit.id,
                        chat_id: &hit.chat_id,
                        provider: &hit.provider,
                        turn_id: hit.turn_id.as_deref(),
                        node_id: hit.node_id.as_deref(),
                        role: &hit.role,
                        created_at: hit.created_at,
                        chapter: hit.chapter.as_ref(),
                        content: crate::search_results::evidence_window_with(
                            &hit.content,
                            &value.query,
                            EXCERPT_CHARS,
                            crate::redaction::Policy::new(false),
                        ),
                        content_truncated: hit.content.chars().count() > EXCERPT_CHARS,
                        metadata: metadata(&hit.metadata),
                        copies: &hit.copies,
                    })
                    .collect(),
            ),
        };
        Self {
            freshness_warnings: &value.freshness_warnings,
            query: &value.query,
            intent: value.intent,
            realized_mode: &value.realized_mode,
            unit: value.unit,
            results,
            next_offset: value.next_offset,
            shared: value.shared,
            shared_error: value.shared_error.as_deref(),
            shared_context_error: value.shared_context_error.as_deref(),
            diagnostics: value.diagnostics.as_ref(),
            notice: value.notice.as_deref(),
        }
    }
}

#[derive(Serialize)]
struct List<'a> {
    chats: Vec<Chat<'a>>,
    next_offset: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    diagnostics: Option<&'a super::chats::Diagnostics>,
}

#[derive(Serialize)]
struct Status<'a> {
    installation: &'a super::installation::Summary,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    connectors: &'a [super::inspection::connectors::ConnectorStatus],
    ready: bool,
    server: &'a Option<crate::config::ServerConnection>,
    history: Option<crate::shared::FreshnessSummary<'a>>,
    uploads: &'a Option<mash_protocol::delivery::Status>,
    upload_error: Option<&'a str>,
    coverage: Option<&'a super::coverage::Report>,
    watcher: Option<&'a crate::watch::Service>,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    rereads: &'a [super::inspection::Reread],
    #[serde(skip_serializing_if = "Option::is_none")]
    memory: Option<&'a super::inspection::ProjectMemory>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memory_error: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    background_annotation: Option<&'a super::inspection::BackgroundAnnotation>,
}

impl<'a> From<&'a StatusResponse> for Status<'a> {
    fn from(value: &'a StatusResponse) -> Self {
        Self {
            installation: &value.installation,
            connectors: &value.connectors,
            ready: value.ready,
            server: &value.server,
            history: value
                .history
                .as_ref()
                .map(crate::shared::Freshness::summary),
            uploads: &value.uploads,
            upload_error: value.upload_error.as_deref(),
            coverage: value.coverage.as_ref(),
            watcher: value.watcher.as_ref(),
            rereads: &value.rereads,
            memory: value.memory.as_ref(),
            memory_error: value.memory_error.as_deref(),
            background_annotation: value.background_annotation.as_ref(),
        }
    }
}

#[cfg(test)]
mod tests;

//! Metadata discovery independent of inference; merge before global pagination.
use super::required_shared;
use crate::AppError;
use crate::chat_catalog::{Chat, Request};
use crate::config::ResolvedConfig;
use crate::shared;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Response {
    pub chats: Vec<Row>,
    pub(crate) next_offset: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) diagnostics: Option<Diagnostics>,
}

/// One listed chat with arguments `view` accepts to read it from the start.
#[derive(Debug, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub chat: Chat,
    /// Absent only when the chat retains no messages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lookup: Option<Lookup>,
}

/// The `view` arguments for a chat's first message, as search hits carry them.
#[derive(Debug, Serialize)]
pub(crate) struct Lookup {
    pub(crate) view: crate::search_results::lookup::View,
}

impl Row {
    /// Keep the source machine in every lookup so chat identities remain unambiguous.
    fn new(mut chat: Chat) -> Self {
        let lookup = chat.first_message_id.take().map(|id| Lookup {
            view: crate::search_results::lookup::View {
                id,
                shared: Some(chat.node_id.clone()),
            },
        });
        Self { chat, lookup }
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Diagnostics {
    returned_results: usize,
    elapsed_ms: u64,
}

/// A bounded catalogue, retaining machine identity even for copied histories.
#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct DashboardCatalog {
    pub(crate) chats: Vec<Chat>,
    pub(crate) local_node: String,
    pub(crate) truncated: bool,
}

pub(super) async fn dashboard(config: &ResolvedConfig) -> Result<DashboardCatalog, AppError> {
    let server = required_shared(config)?;
    let chats = shared::catalog(server).await?;
    let node = server.node_id.clone();
    let output = config.redaction.output();
    crate::blocking(move || Ok(finish_dashboard(chats, node, output))).await
}

fn finish_dashboard(
    mut chats: Vec<Chat>,
    local_node: String,
    output: crate::redaction::Policy,
) -> DashboardCatalog {
    chats.sort_by(|a, b| {
        b.metadata
            .updated_at
            .cmp(&a.metadata.updated_at)
            .then_with(|| a.node_id.cmp(&b.node_id))
            .then_with(|| a.chat_id.cmp(&b.chat_id))
    });
    let truncated = chats.len() > 10_000;
    chats.truncate(10_000);
    // Project/repository values and fallback titles repeat across many chats.
    // Reuse only within this response, under one output policy. No persisted
    // cache can outlive a policy or source change.
    let mut masked = std::collections::HashMap::<String, String>::new();
    for chat in &mut chats {
        // The dashboard needs display metadata, not provenance or entire prompts
        // used as fallback titles. Avoid serializing/redacting unused evidence.
        chat.metadata.enrichment = None;
        chat.first_message_id = None;
        if let Some(title) = &mut chat.metadata.title {
            crate::chat_catalog::headline(title);
        }
        // Redact before the final truncation: cutting a credential could prevent
        // a pattern from recognizing it and expose its prefix in the title.
        let subagent = chat
            .metadata
            .subagent
            .iter_mut()
            .flat_map(crate::subagents::Subagent::texts);
        for value in [
            &mut chat.metadata.title,
            &mut chat.metadata.project,
            &mut chat.metadata.repository,
        ]
        .into_iter()
        .chain(subagent)
        .flatten()
        {
            if let Some(safe) = masked.get(value.as_str()) {
                *value = safe.clone();
            } else {
                let safe = output.text(value);
                masked.insert(std::mem::replace(value, safe.clone()), safe);
            }
        }
        if let Some(title) = &mut chat.metadata.title {
            let first = title
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or(title);
            let mut preview: String = first.chars().take(240).collect();
            if first.chars().count() > 240 {
                preview.push('…');
            }
            *title = preview;
        }
    }
    DashboardCatalog {
        chats,
        local_node,
        truncated,
    }
}

#[tracing::instrument(name = "list_chats", skip_all)]
pub(super) async fn run(
    configuration: &ResolvedConfig,
    input: Request,
    diagnostics: bool,
) -> Result<Response, AppError> {
    input.validate()?;
    let started = std::time::Instant::now();
    let page = shared::list_chats(required_shared(configuration)?, &input).await?;
    if page.chats.len() > input.limit || page.next_offset.is_some_and(|next| next <= input.offset) {
        return Err(AppError::shared("invalid service chat pagination"));
    }
    let mut chats: Vec<_> = page.chats.into_iter().map(Row::new).collect();
    for row in &mut chats {
        row.chat.metadata.redact(configuration.redaction.output());
    }
    let diagnostics = diagnostics.then(|| Diagnostics {
        returned_results: chats.len(),
        elapsed_ms: crate::progress::milliseconds(started),
    });
    Ok(Response {
        chats,
        next_offset: page.next_offset,
        diagnostics,
    })
}

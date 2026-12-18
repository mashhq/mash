use super::{Chats, Context, LISTED, Reader, given, line, parse, read_error};
use axum::{
    Json,
    extract::{Extension, State},
};
use mash_model::{provider::Provider, redaction::Policy};
use mash_protocol::shared::protocol::assistant::{Connection, LocalStatus};
use mash_storage::{
    chat_catalog::{self, Direction, Sort},
    search_results::ChatMetadata,
};
use std::fmt::Write as _;

pub(super) async fn list(
    context: &Context,
    input: chat_catalog::Request,
) -> Result<chat_catalog::Page, String> {
    let Json(page) = crate::chats::list_chats(
        State(context.app.clone()),
        Extension(context.identity.clone()),
        None,
        axum::http::HeaderMap::new(),
        context.asking.clone(),
        Ok(Json(input)),
    )
    .await
    .map_err(read_error)?;
    Ok(page)
}

pub(super) async fn run(
    context: &Context,
    reader: &mut Reader,
    arguments: &str,
) -> Result<String, String> {
    let input: Chats = parse(arguments)?;
    let period = reader.period(input.from.as_deref(), input.to.as_deref())?;
    let (sort, direction) = if input.oldest_first {
        (Sort::CreatedAt, Direction::Asc)
    } else {
        (Sort::UpdatedAt, Direction::Desc)
    };
    let page = list(
        context,
        chat_catalog::Request {
            limit: LISTED,
            offset: input.more.unwrap_or(0),
            sort,
            direction,
            after: period.after,
            before: period.before,
            title_contains: given(input.title_contains),
            provider: input.agent.into_iter().collect(),
            ..Default::default()
        },
    )
    .await?;
    if page.chats.is_empty() {
        return Ok("No chats match.".to_owned());
    }
    let mut shown = String::new();
    for chat in &page.chats {
        let entry = show_chat(reader, chat);
        if shown.chars().count() + entry.chars().count() + 120 >= super::MAX_RESULT {
            break;
        }
        let _ = writeln!(shown, "{entry}");
    }
    let shown_count = shown.lines().count();
    let next = if shown_count < page.chats.len() {
        Some(input.more.unwrap_or(0).saturating_add(shown_count))
    } else {
        page.next_offset
    };
    if let Some(next) = next {
        let _ = writeln!(
            shown,
            "These are {shown_count} chats; list again with more={next}."
        );
    } else {
        let _ = writeln!(shown, "That is all of them: {shown_count} chats.");
    }
    Ok(shown)
}

pub(super) fn project(metadata: &ChatMetadata) -> &str {
    metadata
        .project_name
        .as_deref()
        .or(metadata.project.as_deref())
        .or(metadata.repository.as_deref())
        .unwrap_or_default()
}

pub(super) fn quoted_title(title: Option<&str>) -> String {
    title.filter(|title| !title.trim().is_empty()).map_or_else(
        || "(untitled)".to_owned(),
        |title| serde_json::Value::String(line(title, 110)).to_string(),
    )
}

pub(super) fn show_chat(reader: &mut Reader, chat: &chat_catalog::Chat) -> String {
    chat_line(
        reader,
        &chat.node_id,
        &chat.chat_id,
        chat.provider,
        &chat.metadata,
    )
}

pub(super) fn chat_line(
    reader: &mut Reader,
    node: &str,
    chat: &str,
    provider: Provider,
    metadata: &ChatMetadata,
) -> String {
    reader.saw_chat(node, chat);
    let mut metadata = metadata.clone();
    metadata.redact(Policy::ON);
    let mut shown = format!(
        "chat_id={chat} | {} | {provider}",
        quoted_title(metadata.title.as_deref())
    );
    if node != reader.node {
        let _ = write!(shown, " | on machine {node}");
    }
    if !project(&metadata).is_empty() {
        let _ = write!(shown, " | project {}", line(project(&metadata), 100));
    }
    if let Some(time) = metadata.created_at {
        let _ = write!(shown, " | started {}", reader.time(time));
    }
    if let Some(time) = metadata.updated_at {
        let _ = write!(shown, " | last active {}", reader.time(time));
    }
    shown
}

pub(super) async fn status(
    context: &Context,
    reader: &Reader,
    local: &LocalStatus,
) -> Result<String, String> {
    let fresh = context
        .app
        .store
        .freshness(&context.identity)
        .await
        .map_err(super::lookup_error)?;
    let mut shown = String::from("Mash server: reachable.\n");
    if let Some(node) = fresh.nodes.iter().find(|node| node.node_id == reader.node) {
        let _ = writeln!(
            shown,
            "Search index on this machine: word search current {}; meaning search current {}.",
            node.lexical_current, node.views_current
        );
    }
    if let Some(pending) = local.pending_sources {
        let _ = writeln!(shown, "Queued history uploads: {pending}");
    }
    if let Ok(page) = list(
        context,
        chat_catalog::Request {
            limit: 1,
            ..Default::default()
        },
    )
    .await
        && let Some(chat) = page.chats.first()
    {
        let title = chat
            .metadata
            .title
            .as_deref()
            .map(|title| Policy::ON.text(title));
        let _ = writeln!(
            shown,
            "Newest indexed activity: {} ({})",
            reader.optional_time(chat.metadata.updated_at),
            quoted_title(title.as_deref())
        );
    }
    match local.watcher_running {
        Some(true) => shown.push_str("Background indexing: a watcher is running.\n"),
        Some(false) => shown.push_str("Background indexing: no watcher is running. New history is indexed when an agent session starts, or when mash index is run.\n"),
        None => shown.push_str("Background indexing: machine status unavailable.\n"),
    }
    for agent in &local.agents {
        let connection = match agent.connection {
            Connection::Full => "connected",
            Connection::McpOnly => "tools work, but its plugin is missing or out of date",
            Connection::Missing => "not connected",
        };
        let _ = writeln!(shown, "Agent {}: {connection}", agent.agent.display_name());
        if agent.unverified > 0 {
            let _ = writeln!(
                shown,
                "  {} of its settings could not be verified.",
                agent.unverified
            );
        }
    }
    for node in fresh.nodes.iter().take(60) {
        let synced = node
            .last_synced_at
            .as_deref()
            .and_then(|time| time.parse::<jiff::Timestamp>().ok())
            .map(jiff::Timestamp::as_millisecond);
        let _ = writeln!(
            shown,
            "Machine {}: last synced {}, {} chats",
            node.node_id,
            reader.optional_time(synced),
            node.chats
        );
    }
    shown.push_str("You cannot repair anything. `mash index` indexes new history now.\n");
    Ok(shown)
}

//! Canonical history readers and service readiness inspection.
use super::{ViewResponse, required_shared};
use crate::AppError;
use crate::config::ResolvedConfig;
use crate::shared;
use crate::storage::Storage;
use std::path::Path;

pub(super) async fn list_attachments(
    configuration: &ResolvedConfig,
    database: &Path,
    message: String,
    node: Option<String>,
) -> Result<crate::attachments::Listing, AppError> {
    if let Some(node) = node {
        shared::attachments::list(required_shared(configuration)?, &node, &message).await
    } else {
        let db = database.to_path_buf();
        crate::blocking(move || Storage::open_silver(&db)?.list_attachments(&message)).await
    }
}

pub(super) async fn get_attachment(
    configuration: &ResolvedConfig,
    database: &Path,
    message: String,
    attachment: String,
    node: Option<String>,
) -> Result<crate::attachments::Retrieved, AppError> {
    if let Some(node) = node {
        shared::attachments::get(
            required_shared(configuration)?,
            &node,
            &message,
            &attachment,
        )
        .await
    } else {
        let db = database.to_path_buf();
        crate::blocking(move || Storage::open_silver(&db)?.get_attachment(&message, &attachment))
            .await
    }
}

pub(super) async fn view(
    configuration: &ResolvedConfig,
    database: &Path,
    id: String,
    context: u32,
    node: Option<String>,
) -> Result<ViewResponse, AppError> {
    let output = configuration.redaction.output();
    if let Some(node) = node {
        let mut messages =
            shared::view(required_shared(configuration)?, &node, &id, context).await?;
        if messages.is_empty() {
            return Err(AppError::not_found(format!(
                "node {node:?} has published no message with ID {id:?}; view takes a message ID, not a chat ID: copy lookup.view from a list-chats row or search result"
            )));
        }
        for message in &mut messages {
            message.mask_text(|text| output.text(text));
            output.tools(&mut message.tools);
        }
        Ok(ViewResponse::messages(id, messages))
    } else {
        let database = database.to_path_buf();
        crate::blocking(move || local_view(&database, id, context, output)).await
    }
}

/// Rewrites an unreachable-local-Qdrant error into one sequence that also
/// says what history silver already holds and the commands that read it
/// without Qdrant, ending with the caller's `next_step`. Call it only
/// when silver is current: after its commit (`index`) or for reads (`search`).
pub(super) async fn qdrant_unavailable(
    configuration: &ResolvedConfig,
    database: &Path,
    mut error: AppError,
    next_step: &str,
) -> AppError {
    let path = database.to_path_buf();
    let chats = crate::blocking(move || Storage::open_silver(&path)?.silver_counts())
        .await
        .map_or(0, |counts| counts.chats);
    let note = (chats > 0).then(|| {
        let (noun, them) = if chats == 1 {
            ("chat is", "it")
        } else {
            ("chats are", "them")
        };
        format!(
            "Your {chats} indexed {noun} saved on this machine. Word search with `mash search`, `mash list-chats` and `mash view <message id>` (MCP `search`, `list_chats` and `view`) read {them} without Qdrant."
        )
    });
    // What was saved comes first: it is what the reader can use right now.
    let url = &configuration.qdrant.url;
    if let Some(message) = crate::views::qdrant::unavailable_message(url, None, next_step) {
        error.error.message = note.map_or_else(String::new, |note| note + " ") + &message;
    }
    error.error.recommended_action = Some(crate::Action::StartQdrant);
    error
}

mod status;
pub(super) use status::status;

pub(super) async fn chat_messages(
    configuration: &ResolvedConfig,
    database: &Path,
    chat_id: String,
    offset: u32,
    limit: u32,
    node: Option<String>,
    shared: bool,
) -> Result<ViewResponse, AppError> {
    if limit == 0 || limit > 500 {
        return Err(AppError::usage("chat page limit must be between 1 and 500"));
    }
    let output = configuration.redaction.output();
    if let Some(node) = source_node(configuration, node, shared)? {
        let mut messages = shared::chat_page(
            required_shared(configuration)?,
            &shared::protocol::ChatPage {
                node_id: node,
                chat_id: chat_id.clone(),
                offset,
                limit,
            },
        )
        .await?;
        for message in &mut messages {
            message.mask_text(|text| output.text(text));
            output.tools(&mut message.tools);
            output.attachments(&mut message.attachments);
        }
        return Ok(ViewResponse::messages(chat_id, messages));
    }
    let database = database.to_path_buf();
    crate::blocking(move || {
        let storage = Storage::open_silver(&database)?;
        let mut messages = storage.chat_messages(&chat_id, i64::from(offset), i64::from(limit))?;
        for message in &mut messages {
            message.mask_text(|text| output.text(text));
            output.tools(&mut message.tools);
            message.attachments = storage.list_attachments(&message.id)?.attachments;
            output.attachments(&mut message.attachments);
        }
        // A page states the chat's length, so a reader can go to its end.
        let chat = match messages.first() {
            Some(first) => storage.chat_window(&first.id, &messages)?,
            None => None,
        };
        Ok(ViewResponse {
            id: chat_id,
            chat,
            notice: None,
            messages,
        })
    })
    .await
}

/// The node whose published copy a dashboard read names, or `None` to read
/// this machine's own index: a shared read always names one, and this
/// machine's own node ID (`local` when unshared) reads locally.
pub(super) fn source_node(
    configuration: &ResolvedConfig,
    node: Option<String>,
    shared: bool,
) -> Result<Option<String>, AppError> {
    if shared && node.as_ref().is_none_or(String::is_empty) {
        return Err(AppError::usage("shared chat reads require a source node"));
    }
    let own = configuration
        .shared
        .as_ref()
        .map_or("local", |shared| shared.node_id.as_str());
    Ok(node.filter(|node| shared || node != own))
}

/// One attachment of a message the dashboard shows, from the same source as
/// its chat page, with its name masked as that page masks it.
pub(super) async fn chat_attachment(
    configuration: &ResolvedConfig,
    database: &Path,
    read: super::models::ChatAttachment,
) -> Result<crate::attachments::Retrieved, AppError> {
    let remote = source_node(configuration, read.node, read.shared)?;
    let mut file = get_attachment(
        configuration,
        database,
        read.message_id,
        read.attachment_id,
        remote,
    )
    .await?;
    configuration
        .redaction
        .output()
        .attachments(std::slice::from_mut(&mut file.attachment));
    Ok(file)
}

fn local_view(
    database_path: &Path,
    id: String,
    context: u32,
    output: crate::redaction::Policy,
) -> Result<ViewResponse, AppError> {
    let storage = Storage::open_silver(database_path)?;
    let mut messages = storage.view(&id, context)?;
    if messages.is_empty() {
        return Err(missing_message(&id, storage.unmatched_id(&id)?));
    }
    for message in &mut messages {
        message.mask_text(|text| output.text(text));
        output.tools(&mut message.tools);
        message.attachments = storage.list_attachments(&message.id)?.attachments;
    }
    let chat = storage.chat_window(&id, &messages)?;
    Ok(ViewResponse::window(id, chat, messages))
}

/// Chat and message IDs are separate namespaces, so view never reinterprets
/// an ID; it names the chat's first message when the ID belongs to a chat.
fn missing_message(id: &str, unmatched: crate::storage::UnmatchedId) -> AppError {
    use crate::storage::UnmatchedId;
    AppError::not_found(match unmatched {
        UnmatchedId::Chat { first } => format!(
            "{id:?} is a chat ID, but view takes a message ID; to read this chat from its start, view its first message {first:?} (lookup.view in list-chats rows and search results)"
        ),
        UnmatchedId::EmptyChat => {
            format!("{id:?} is a chat ID, and that chat retains no messages to view")
        }
        UnmatchedId::Unknown => format!(
            "no message with ID {id:?}; view takes a message ID, not a chat ID: copy lookup.view from a list-chats row or search result"
        ),
    })
}

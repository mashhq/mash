//! Canonical history readers and service readiness inspection.
use super::{ViewResponse, required_shared};
use crate::{AppError, config::ResolvedConfig, shared};

mod background;
pub(super) mod chapters;
pub(super) mod connectors;
mod memory;
mod reread;
mod status;
pub use background::BackgroundAnnotation;
pub(super) use chapters::chapters;
pub use memory::ProjectMemory;
pub use reread::Reread;
pub(super) use status::status;

pub(super) fn source_node(
    configuration: &ResolvedConfig,
    node: Option<String>,
) -> Result<String, AppError> {
    let server = required_shared(configuration)?;
    match node {
        Some(node) if node.is_empty() => Err(AppError::usage("machine identity cannot be empty")),
        Some(node) => Ok(node),
        None => Ok(server.node_id.clone()),
    }
}

pub(super) async fn list_attachments(
    configuration: &ResolvedConfig,
    message: String,
    node: Option<String>,
) -> Result<crate::attachments::Listing, AppError> {
    let node = source_node(configuration, node)?;
    shared::attachments::list(required_shared(configuration)?, &node, &message).await
}

pub(super) async fn get_attachment(
    configuration: &ResolvedConfig,
    message: String,
    attachment: String,
    node: Option<String>,
) -> Result<crate::attachments::Retrieved, AppError> {
    let node = source_node(configuration, node)?;
    shared::attachments::get(
        required_shared(configuration)?,
        &node,
        &message,
        &attachment,
    )
    .await
}

/// `id` names a message, or a chat, which opens at its first message: the
/// same window that message's own ID gives.
pub(super) async fn view(
    configuration: &ResolvedConfig,
    id: String,
    context: u32,
    node: Option<String>,
    with_chapters: bool,
) -> Result<ViewResponse, AppError> {
    let node = source_node(configuration, node)?;
    let server = required_shared(configuration)?;
    let mut window = shared::view(server, &node, &id, context).await?;
    if window.messages.is_empty() {
        let first = first_message(configuration, &node, &id).await?;
        window = shared::view(server, &node, &first, context).await?;
        if window.messages.is_empty() {
            // Forgotten between the two reads.
            return Err(AppError::not_found(format!(
                "chat {id:?} on machine {node:?} no longer has its first message {first:?}; view it again"
            )));
        }
    }
    mask_messages(configuration, &mut window.messages);
    let found = if with_chapters {
        chapters::beside_view(configuration, &node, window.chat.as_ref()).await
    } else {
        None
    };
    let mut view = ViewResponse::window(id, window.chat, window.messages);
    view.chapters = found;
    Ok(view)
}

/// The first message of the chat `id` names, for an ID that is no message.
async fn first_message(
    configuration: &ResolvedConfig,
    node: &str,
    id: &str,
) -> Result<String, AppError> {
    let window = shared::chat_page(
        required_shared(configuration)?,
        &shared::protocol::ChatPage {
            node_id: node.to_owned(),
            chat_id: id.to_owned(),
            offset: 0,
            limit: 1,
        },
    )
    .await?;
    match (window.chat, window.messages.into_iter().next()) {
        (Some(_), Some(first)) => Ok(first.id),
        (Some(_), None) => Err(AppError::not_found(format!(
            "chat {id:?} on machine {node:?} retains no messages"
        ))),
        (None, _) => Err(AppError::not_found(format!(
            "machine {node:?} has no message or chat with ID {id:?}. Use lookup.view from a chat or search result."
        ))),
    }
}

pub(super) async fn chat_messages(
    configuration: &ResolvedConfig,
    chat_id: String,
    offset: u32,
    limit: u32,
    node: Option<String>,
) -> Result<ViewResponse, AppError> {
    if limit == 0 || limit > 500 {
        return Err(AppError::usage("chat page limit must be between 1 and 500"));
    }
    let node = source_node(configuration, node)?;
    let mut window = shared::chat_page(
        required_shared(configuration)?,
        &shared::protocol::ChatPage {
            node_id: node,
            chat_id: chat_id.clone(),
            offset,
            limit,
        },
    )
    .await?;
    mask_messages(configuration, &mut window.messages);
    Ok(ViewResponse::window(chat_id, window.chat, window.messages))
}

fn mask_messages(configuration: &ResolvedConfig, messages: &mut [crate::storage::Message]) {
    let output = configuration.redaction.output();
    for message in messages {
        message.mask_text(|text| output.text(text));
        output.tools(&mut message.tools);
        output.attachments(&mut message.attachments);
    }
}

pub(super) async fn chat_attachment(
    configuration: &ResolvedConfig,
    read: super::models::ChatAttachment,
) -> Result<crate::attachments::Retrieved, AppError> {
    let mut file = get_attachment(
        configuration,
        read.message_id,
        read.attachment_id,
        read.node,
    )
    .await?;
    configuration
        .redaction
        .output()
        .attachments(std::slice::from_mut(&mut file.attachment));
    Ok(file)
}

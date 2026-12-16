//! A chat's chapters, read from the service and masked for this machine.
use super::{required_shared, source_node};
use crate::shared::protocol::chapters::{Chapters, ChatChapters};
use crate::{AppError, config::ResolvedConfig, shared};

pub(in crate::core) async fn chapters(
    configuration: &ResolvedConfig,
    chat_id: String,
    node: Option<String>,
) -> Result<ChatChapters, AppError> {
    let node = source_node(configuration, node)?;
    read(configuration, node, chat_id).await
}

pub(super) async fn read(
    configuration: &ResolvedConfig,
    node_id: String,
    chat_id: String,
) -> Result<ChatChapters, AppError> {
    let found = shared::chapters(
        required_shared(configuration)?,
        &Chapters { node_id, chat_id },
    )
    .await?;
    Ok(masked(configuration, found))
}

/// Every text the chapters carry, masked for this machine.
fn masked(configuration: &ResolvedConfig, mut found: ChatChapters) -> ChatChapters {
    let output = configuration.redaction.output();
    if let Some(summary) = &mut found.summary {
        *summary = output.text(summary);
    }
    for chapter in &mut found.chapters {
        for text in [
            &mut chapter.opening,
            &mut chapter.title,
            &mut chapter.description,
        ]
        .into_iter()
        .flatten()
        {
            *text = output.text(text);
        }
    }
    found
}

/// The chapters `view` shows beside its messages: only a chat that has some,
/// and never at the cost of the view, which answers without them when the
/// service cannot say.
pub(super) async fn beside_view(
    configuration: &ResolvedConfig,
    node: &str,
    chat: Option<&crate::storage::ChatWindow>,
) -> Option<ChatChapters> {
    let chat = chat?;
    read(configuration, node.to_owned(), chat.chat_id.clone())
        .await
        .ok()
        .filter(|found| !found.chapters.is_empty())
}

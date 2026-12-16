//! Attachment reads through the authenticated service API.
use super::client::{self, Endpoint};
use crate::{
    AppError,
    attachments::{Listing, Request, Retrieved},
    config::SharedConfig,
};

pub async fn list(config: &SharedConfig, node: &str, message: &str) -> Result<Listing, AppError> {
    client::post(
        config,
        Endpoint::Attachments,
        &Request {
            node_id: node.into(),
            message_id: message.into(),
            attachment_id: None,
        },
    )
    .await
}
pub async fn get(
    config: &SharedConfig,
    node: &str,
    message: &str,
    attachment: &str,
) -> Result<Retrieved, AppError> {
    client::post(
        config,
        Endpoint::Attachment,
        &Request {
            node_id: node.into(),
            message_id: message.into(),
            attachment_id: Some(attachment.into()),
        },
    )
    .await
}

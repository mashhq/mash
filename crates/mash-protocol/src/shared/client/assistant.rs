//! The service's model gateway, as this machine reads it: whether the
//! service makes model requests for this machine's group, with which models
//! and dialect, and what the group spent this month. The requests
//! themselves go to `/v1/assistant/{dialect}` through Mash's model client,
//! with this machine's credential.
use super::{Endpoint, get};
use crate::shared::protocol::assistant::AssistantStatus;
use crate::{AppError, config::SharedConfig};

pub async fn status(config: &SharedConfig) -> Result<AssistantStatus, AppError> {
    get(config, Endpoint::Assistant).await
}

//! The service's model gateway, as this machine reads it: whether the
//! service makes model requests for this machine's group, with which models
//! and dialect, and what the group spent this month. The requests
//! themselves go to `/v1/assistant/{dialect}` through Mash's model client,
//! with this machine's credential.
use super::{Endpoint, get};
use crate::shared::protocol::assistant::{AssistantStatus, Question};
use crate::{AppError, config::SharedConfig};

pub async fn status(config: &SharedConfig) -> Result<AssistantStatus, AppError> {
    get(config, Endpoint::Assistant).await
}

/// Open the event stream once. Admission, lookups, and model spend belong to
/// the Mash service; dropping the response cancels the caller's subscription.
pub async fn ask(
    config: &SharedConfig,
    question: &Question,
) -> Result<reqwest::Response, AppError> {
    use tracing::Instrument;
    let span = tracing::info_span!("assistant_relay", trace_id = tracing::field::Empty);
    let request = super::request(config, reqwest::Method::POST, Endpoint::AssistantAsk)?;
    let response = super::correlate(request, &span)
        .json(question)
        .send()
        .instrument(span)
        .await
        .map_err(|_| AppError::shared("could not reach the Mash assistant"))?;
    super::window::check(&response)?;
    Ok(response)
}

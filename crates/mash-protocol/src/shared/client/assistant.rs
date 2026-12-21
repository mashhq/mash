//! The service's model gateway, as this machine reads it: whether the
//! service makes model requests for this machine's group, with which models
//! and dialect, and what the group spent this month. The requests
//! themselves go to `/v1/assistant/{dialect}` through Mash's model client,
//! with this machine's credential.
use super::{Endpoint, get};
use crate::shared::protocol::assistant::{
    AssistantStatus, CONVERSATION_HEADER, HANDOFF_HEADER, Question, validate_conversation_id,
};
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
    ask_in_conversation(config, question, None, false).await
}

pub async fn ask_in_conversation(
    config: &SharedConfig,
    question: &Question,
    conversation_id: Option<&str>,
    handoff: bool,
) -> Result<reqwest::Response, AppError> {
    use tracing::Instrument;
    let span = tracing::info_span!("assistant_relay", trace_id = tracing::field::Empty);
    let mut request = super::request(config, reqwest::Method::POST, Endpoint::AssistantAsk)?;
    if let Some(id) = conversation_id {
        validate_conversation_id(id)?;
        request = request.header(CONVERSATION_HEADER, id);
    }
    if handoff {
        request = request.header(HANDOFF_HEADER, "1");
    }
    let response = super::correlate(request, &span)
        .json(question)
        .send()
        .instrument(span)
        .await
        .map_err(|_| AppError::shared("could not reach the Mash assistant"))?;
    super::window::check(&response)?;
    Ok(response)
}

pub async fn question_error(response: reqwest::Response) -> AppError {
    match response.status().as_u16() {
        400 | 413 => AppError::usage("the Mash service rejected the assistant question"),
        401 => super::unauthorized_answer(response).await,
        404 => AppError::shared(
            "this Mash service does not support assistant questions; update the service",
        ),
        409 => AppError::usage(
            "Mashy is unavailable for this group; check the Mash service’s assistant settings",
        ),
        429 => AppError::shared("Mashy is answering other questions; try again when one finishes"),
        _ => AppError::shared("the Mash service could not answer the assistant question"),
    }
}

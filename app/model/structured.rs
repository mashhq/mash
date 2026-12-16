//! One bounded request whose reply must match a JSON Schema, with no tools:
//! what annotation asks of the configured service.
use super::Message;
use crate::{AppError, config::ReasoningEffort};
use rig_core::completion::{AssistantContent, CompletionRequest, FinishReason};
use std::time::Duration;

/// The service and model a request goes to, and the key it is sent with.
pub struct Endpoint<'a> {
    pub base_url: &'a str,
    pub token: &'a str,
    pub model: &'a str,
    pub reasoning_effort: Option<ReasoningEffort>,
}

/// How large and how long one exchange may be.
#[derive(Clone, Copy)]
pub struct Limits {
    /// Reply tokens, reasoning included.
    pub max_tokens: u32,
    pub timeout: Duration,
    /// Bytes of the request body.
    pub max_request: usize,
    /// Bytes of the response body.
    pub max_response: usize,
}

/// What came back: the reply's text, the tokens the service reported and,
/// where it reports them, what it charged and how many of the output
/// tokens were reasoning.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub text: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub accounting: super::transport::Accounting,
}

/// Why a request failed, as a caller decides what it means for the work
/// after it: a refused key, missing credit or an unsupported request fail
/// every request alike; a limit on requests asks for no more for now; a
/// reply cut short, the service failing or no answer in time may be this
/// request's alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// 401 or 403: the key is refused.
    Refused,
    /// 402: the account needs credit.
    Credit,
    /// 400, 404 or 422: the service does not take this request or model.
    Unsupported,
    /// 429: the service is limiting requests.
    Limited,
    /// The reply ran out of room.
    Length,
    /// Another status, no answer, or no answer in time.
    Unanswered,
}

impl Failure {
    /// Whether every request would meet it too (a refused key, no credit,
    /// a request the service does not take, a limit on requests), so the
    /// work it belongs to stops rather than going on to the next request.
    pub const fn stops_work(self) -> bool {
        matches!(
            self,
            Self::Refused | Self::Credit | Self::Unsupported | Self::Limited
        )
    }
}

/// A failed request: why, and what to say.
#[derive(Debug)]
pub struct Failed {
    pub failure: Failure,
    pub error: AppError,
}

impl From<Failed> for AppError {
    fn from(failed: Failed) -> Self {
        failed.error
    }
}

/// One request, sent once. A reply cut off at its length limit is an error,
/// as is any failure of the service; neither is retried here or by the
/// transport, and the caller must not retry it either.
pub async fn structured(
    endpoint: &Endpoint<'_>,
    messages: &[Message],
    schema: schemars::Schema,
    limits: Limits,
) -> Result<Reply, Failed> {
    let failed = |failure, error| Failed { failure, error };
    structured_inner(endpoint, messages, schema, limits)
        .await
        .map_err(|(failure, error)| failed(failure, error))
}

async fn structured_inner(
    endpoint: &Endpoint<'_>,
    messages: &[Message],
    schema: schemars::Schema,
    limits: Limits,
) -> Result<Reply, (Failure, AppError)> {
    let unanswered = |error: AppError| (Failure::Unanswered, error);
    let transport =
        super::completion::transport(limits.timeout, limits.max_request, limits.max_response)
            .map_err(unanswered)?;
    let accounting = transport.accounting.clone();
    let model =
        super::completion::model(endpoint.base_url, endpoint.token, endpoint.model, transport);
    let mut additional = serde_json::json!({"stream": false});
    if let Some(reasoning) = endpoint.reasoning_effort {
        additional["reasoning_effort"] = serde_json::to_value(reasoning)
            .map_err(|_| unanswered(AppError::internal("encode model reasoning")))?;
    }
    if super::completion::is_openrouter(endpoint.base_url) {
        additional["provider"] = serde_json::json!({"require_parameters": true});
    }
    let mut request = CompletionRequest::new("")
        .max_tokens(u64::from(limits.max_tokens))
        .output_schema(schema)
        .additional_params(additional);
    request.chat_history = super::completion::history(messages).map_err(unanswered)?;
    let response = model.call(request).await.map_err(|error| {
        let said = |failure, text: &str| (failure, AppError::configuration(text));
        match error.provider_response_status().map(|status| status.as_u16()) {
            Some(402) => said(
                Failure::Credit,
                "The model service needs more credits. Nothing was kept, and it was not retried.",
            ),
            Some(401 | 403) => said(
                Failure::Refused,
                "The model service refused the key. Nothing was kept, and it was not retried.",
            ),
            Some(400 | 404 | 422) => said(
                Failure::Unsupported,
                "The model service refused the request. It must support strict JSON Schema output for the configured model. Nothing was kept, and it was not retried.",
            ),
            Some(429) => said(
                Failure::Limited,
                "The model service is limiting requests. Nothing was kept, and it was not retried.",
            ),
            _ => said(
                Failure::Unanswered,
                "The model request failed. It was not retried.",
            ),
        }
    })?;
    if response.finish_reason() == Some(FinishReason::Length) {
        return Err((
            Failure::Length,
            AppError::configuration(
                "The model ran out of room before finishing its reply. Nothing was kept, and it was not retried.",
            ),
        ));
    }
    Ok(Reply {
        text: AssistantContent::concat_text(&response.choice),
        input_tokens: response.usage.input_tokens,
        output_tokens: response.usage.output_tokens,
        accounting: accounting
            .lock()
            .ok()
            .and_then(|kept| *kept)
            .unwrap_or_default(),
    })
}

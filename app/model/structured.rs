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

/// What came back: the reply's text and the tokens the service reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

/// One request, sent once. A reply cut off at its length limit is an error,
/// as is any failure of the service; neither is retried here or by the
/// transport, and the caller must not retry it either.
pub async fn structured(
    endpoint: &Endpoint<'_>,
    messages: &[Message],
    schema: schemars::Schema,
    limits: Limits,
) -> Result<Reply, AppError> {
    let model = super::completion::model(
        endpoint.base_url,
        endpoint.token,
        endpoint.model,
        super::completion::transport(limits.timeout, limits.max_request, limits.max_response)?,
    );
    let mut additional = serde_json::json!({"stream": false});
    if let Some(reasoning) = endpoint.reasoning_effort {
        additional["reasoning_effort"] = serde_json::to_value(reasoning)
            .map_err(|_| AppError::internal("encode model reasoning"))?;
    }
    if super::completion::is_openrouter(endpoint.base_url) {
        additional["provider"] = serde_json::json!({"require_parameters": true});
    }
    let mut request = CompletionRequest::new("")
        .max_tokens(u64::from(limits.max_tokens))
        .output_schema(schema)
        .additional_params(additional);
    request.chat_history = super::completion::history(messages)?;
    let response = model.call(request).await.map_err(|error| {
        match error.provider_response_status().map(|status| status.as_u16()) {
            Some(402) => AppError::configuration(
                "The model service needs more credits. Nothing was kept, and it was not retried.",
            ),
            Some(401 | 403) => AppError::configuration(
                "The model service refused the key. Nothing was kept, and it was not retried.",
            ),
            Some(400 | 404 | 422) => AppError::configuration(
                "The model service refused the request. It must support strict JSON Schema output for the configured model. Nothing was kept, and it was not retried.",
            ),
            Some(429) => AppError::configuration(
                "The model service is limiting requests. Nothing was kept, and it was not retried.",
            ),
            _ => AppError::configuration("The model request failed. It was not retried."),
        }
    })?;
    if response.finish_reason() == Some(FinishReason::Length) {
        return Err(AppError::configuration(
            "The model ran out of room before finishing its reply. Nothing was kept, and it was not retried.",
        ));
    }
    Ok(Reply {
        text: AssistantContent::concat_text(&response.choice),
        input_tokens: response.usage.input_tokens,
        output_tokens: response.usage.output_tokens,
    })
}

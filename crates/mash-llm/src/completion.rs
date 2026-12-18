//! Provider-neutral completions; Mash owns the conversation and its limits.
use super::{CLIENT, Completion, Message, transport::Transport};
use crate::{AppError, config::Assistant};
use rig_core::{
    completion::{
        AssistantContent, CompletionRequest, FinishReason, Message as RigMessage, ToolDefinition,
        message::{AssistantMessage, CallId, ToolCall, ToolChoice, ToolFunction, ToolName},
    },
    providers::openai::{
        OpenAIConfig,
        wire::{Chat, OPENAI, OPENROUTER},
    },
};
use rig_http::http_client::HttpClientExt;
use std::{collections::HashMap, sync::Arc, time::Duration};

/// Whether requests to `base_url` are built in `OpenRouter`'s dialect: on
/// its own host, or through the service's gateway for it, which sends them
/// on unchanged.
pub(super) fn is_openrouter(base_url: &str) -> bool {
    reqwest::Url::parse(base_url).is_ok_and(|url| url.host_str() == Some("openrouter.ai"))
        || super::gateway::is_openrouter(base_url)
}

pub(super) fn model(
    base_url: &str,
    token: &str,
    name: &str,
    transport: impl HttpClientExt + 'static,
) -> rig_core::Model<Chat> {
    let dialect = if is_openrouter(base_url) {
        &OPENROUTER
    } else {
        &OPENAI
    };
    let mut config = OpenAIConfig::with_key(dialect, token.to_owned()).with_base_url(base_url);
    // A report requires both schema and tools on every request.
    config.dialect.quirks.response_format_with_tools = true;
    config.connect(transport).chat(name)
}

/// The bounded, single-attempt transport for one exchange.
pub(super) fn transport(
    timeout: Duration,
    max_request: usize,
    max_response: usize,
) -> Result<Transport, AppError> {
    let client = CLIENT
        .as_ref()
        .map_err(|_| AppError::configuration("The model client is unavailable."))?;
    Ok(Transport {
        client: client.clone(),
        timeout,
        max_request,
        max_response,
        accounting: std::sync::Arc::default(),
    })
}

pub(super) fn history(messages: &[Message]) -> Result<Vec<Arc<RigMessage>>, AppError> {
    let mut names = HashMap::new();
    messages
        .iter()
        .map(|message| {
            let content = message.content.clone().unwrap_or_default();
            let message = match message.role {
                "system" => RigMessage::system(content),
                "user" => RigMessage::user(content),
                "assistant" => {
                    let mut blocks = Vec::new();
                    if !content.is_empty() {
                        blocks.push(AssistantContent::text(content));
                    }
                    for call in &message.tool_calls {
                        let name = ToolName::new(call.function.name.clone()).map_err(|_| {
                            AppError::configuration("The model returned an invalid lookup.")
                        })?;
                        names.insert(call.id.clone(), name.clone());
                        blocks.push(AssistantContent::ToolCall(ToolCall::from_wire(
                            call.id.clone(),
                            ToolFunction::parse(name, &call.function.arguments),
                        )));
                    }
                    RigMessage::Assistant(AssistantMessage::new(blocks))
                }
                "tool" => {
                    let id = message
                        .tool_call_id
                        .as_ref()
                        .ok_or_else(|| AppError::internal("missing lookup ID"))?;
                    let name = names
                        .get(id)
                        .cloned()
                        .ok_or_else(|| AppError::internal("unknown lookup ID"))?;
                    RigMessage::tool_result(CallId::from_wire(id.clone()), name, content)
                }
                _ => return Err(AppError::internal("invalid model conversation")),
            };
            Ok(Arc::new(message))
        })
        .collect()
}

/// A bounded text-only exchange, with no automatic retry.
pub async fn text(
    assistant: &Assistant,
    token: &str,
    messages: &[Message],
    max_tokens: u32,
    max_input: usize,
    max_response: usize,
    timeout: Duration,
) -> Result<String, AppError> {
    let model = model(
        &assistant.base_url,
        token,
        assistant.reflection_model(),
        transport(timeout, max_input, max_response)?,
    );
    let history = history(messages)?;
    let mut additional = assistant
        .reasoning()
        .fields(is_openrouter(&assistant.base_url));
    additional.insert("stream".to_owned(), false.into());
    let mut request = CompletionRequest::new("")
        .max_tokens(u64::from(max_tokens))
        .additional_params(serde_json::Value::Object(additional));
    request.chat_history = history;
    let response = model.call(request).await.map_err(|error| {
        if error.provider_response_status().is_some_and(|status| status.as_u16() == 402) {
            AppError::configuration("The model service needs more credits before Mashy can summarize. Nothing was kept, and it was not retried.")
        } else {
            AppError::configuration("The model request failed. It was not retried.")
        }
    })?;
    if response.finish_reason() == Some(FinishReason::Length) {
        return Err(AppError::configuration(
            "Mashy ran out of room before finishing the summary. Nothing was kept, and it was not retried.",
        ));
    }
    Ok(AssistantContent::concat_text(&response.choice))
}

/// A report section request: Rig handles the provider's wire, Mash handles
/// lookup execution, correction, citation checks and persistence.
pub async fn section(
    assistant: &Assistant,
    token: &str,
    completion: Completion<'_>,
    schema: schemars::Schema,
    timeout: Duration,
    max_input: usize,
    max_response: usize,
) -> Result<rig_core::completion::CompletionResponse, AppError> {
    section_on(
        &assistant.base_url,
        token,
        completion,
        schema,
        transport(timeout, max_input, max_response)?,
    )
    .await
}

/// Run the same structured section over the service's metered model path.
pub async fn section_on(
    base_url: &str,
    token: &str,
    completion: Completion<'_>,
    schema: schemars::Schema,
    transport: impl HttpClientExt + 'static,
) -> Result<rig_core::completion::CompletionResponse, AppError> {
    let model = model(base_url, token, completion.model, transport);
    let openrouter = is_openrouter(base_url);
    let mut additional = completion.reasoning.fields(openrouter);
    additional.insert("stream".to_owned(), false.into());
    if openrouter {
        additional.insert(
            "provider".to_owned(),
            serde_json::json!({"require_parameters": true}),
        );
    }
    let mut request = CompletionRequest::new("")
        .max_tokens(u64::from(completion.max_tokens))
        .tool_choice(if completion.tool_choice == "none" {
            ToolChoice::None
        } else {
            ToolChoice::Auto
        })
        .output_schema(schema)
        .additional_params(serde_json::Value::Object(additional));
    request.chat_history = history(completion.messages)?;
    for tool in completion.tools {
        let name = ToolName::new(tool.function.name.clone())
            .map_err(|_| AppError::internal("invalid lookup name"))?;
        request = request.tool(ToolDefinition::new(
            name,
            &tool.function.description,
            tool.function.parameters.clone(),
        ));
    }
    model.call(request).await.map_err(|error| {
        match error.provider_response_status().map(|status| status.as_u16()) {
            Some(402) => AppError::configuration("The model service needs more credits before Mashy can write. Nothing was saved, and it was not retried."),
            Some(400 | 404 | 422) => AppError::configuration("The model service refused the reflection request. It must support strict JSON Schema output together with tools and the configured reasoning and token allowance. Check the model and endpoint. Nothing was saved, and it was not retried."),
            _ => AppError::configuration("The model request failed. It was not retried."),
        }
    })
}

/// A streamed Mashy turn. The caller owns the lookup loop and all rendering.
pub fn stream(
    assistant: &Assistant,
    token: &str,
    messages: &[Message],
    tools: &[super::Tool],
    max_tokens: u32,
    timeout: Duration,
) -> Result<rig_core::streaming::CompletionStream, AppError> {
    stream_on(
        &assistant.base_url,
        token,
        Completion {
            model: &assistant.model,
            messages,
            tools,
            tool_choice: "auto",
            stream: true,
            max_tokens,
            reasoning: assistant.reasoning(),
        },
        transport(timeout, 512 * 1024, 2 * 1024 * 1024)?,
    )
}

/// Stream a Mashy turn over the service's metered model path.
pub fn stream_on(
    base_url: &str,
    token: &str,
    completion: Completion<'_>,
    transport: impl HttpClientExt + 'static,
) -> Result<rig_core::streaming::CompletionStream, AppError> {
    let model = model(base_url, token, completion.model, transport);
    let additional = completion.reasoning.fields(is_openrouter(base_url));
    let mut request = CompletionRequest::new("")
        .max_tokens(u64::from(completion.max_tokens))
        .tool_choice(ToolChoice::Auto)
        .additional_params(serde_json::Value::Object(additional));
    request.chat_history = history(completion.messages)?;
    for tool in completion.tools {
        let name = ToolName::new(tool.function.name.clone())
            .map_err(|_| AppError::internal("invalid lookup name"))?;
        request = request.tool(ToolDefinition::new(
            name,
            &tool.function.description,
            tool.function.parameters.clone(),
        ));
    }
    model
        .stream(request)
        .map_err(|_| AppError::configuration("The model request failed. It was not retried."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openrouter_routing_uses_the_exact_host() {
        for (url, expected) in [
            ("https://openrouter.ai/api/v1", true),
            ("https://OPENROUTER.AI/api/v1/", true),
            ("https://openrouter.ai.example.com/v1", false),
            ("https://example.com/openrouter.ai", false),
            ("http://127.0.0.1:1234/v1", false),
            ("http://127.0.0.1:8787/v1/assistant/openrouter", true),
            ("http://127.0.0.1:8787/v1/assistant/openai", false),
        ] {
            let assistant: Assistant = serde_json::from_value(serde_json::json!({
                "base_url": url, "token_env": "KEY", "model": "fixture/model"
            }))
            .unwrap();
            assert_eq!(is_openrouter(&assistant.base_url), expected);
        }
    }
}

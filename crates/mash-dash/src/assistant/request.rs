//! A single bounded request to the configured model service.
use super::{
    Assistant, CLIENT, Completion, DEADLINE, MAX_REPLY_TOKENS, Message, Reason, Stop, Tool, failed,
};

/// Sends the conversation to the model's service, once: a request that may
/// have been billed is never sent again.
pub(super) async fn send(
    assistant: &Assistant,
    token: &str,
    messages: &[Message],
    tools: &[Tool],
) -> Result<reqwest::Response, Stop> {
    let unreachable = || failed(Reason::Unreachable, "Couldn’t reach the model.");
    let client = CLIENT.as_ref().map_err(|_| unreachable())?;
    let request = client
        .post(assistant.endpoint())
        .bearer_auth(token)
        .timeout(DEADLINE)
        .json(&Completion {
            model: &assistant.model,
            messages,
            tools,
            tool_choice: "auto",
            stream: true,
            max_tokens: MAX_REPLY_TOKENS,
            reasoning_effort: assistant.reasoning_effort,
        });
    let response = request.send().await.map_err(|error| {
        tracing::warn!(
            timeout = error.is_timeout(),
            connect = error.is_connect(),
            "assistant_model_unreachable"
        );
        unreachable()
    })?;
    Ok(response)
}

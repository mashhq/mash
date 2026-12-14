//! Mashy's side of writing a reflection: what it is told, one exchange with
//! the model service, and reading its draft.
use crate::{
    AppError,
    assistant::{Call, Completion, Function, Message, Tool},
    config::Assistant,
};
use serde::Deserialize;
use std::time::Duration;

/// The largest context sent: it is bounded well below this.
pub(super) const MAX_INPUT: usize = 512 * 1024;
/// The whole response, with the reasoning some services return beside it.
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
/// Keep the five-minute default, scaling with an explicitly larger allowance.
/// Configuration caps the allowance at 100,000 tokens (20 minutes 50 seconds).
fn exchange_timeout(tokens: u32) -> Duration {
    Duration::from_secs(
        (u64::from(tokens.min(100_000)) * 300)
            .div_ceil(24_000)
            .max(300),
    )
}
const CUT_OFF: &str = "Mashy ran out of room before finishing the reflection. Nothing was saved, and it was not retried.";
const NO_CREDITS: &str = "The model service needs more credits before Mashy can write. Nothing was saved, and it was not retried.";

/// One reply: text, or lookups the model asked for.
pub(super) struct Turn {
    pub(super) text: Option<String>,
    pub(super) calls: Vec<Call>,
}

#[derive(Deserialize)]
struct Response {
    choices: Vec<Choice>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    completion_tokens_details: Option<CompletionDetails>,
}

#[derive(Deserialize)]
struct CompletionDetails {
    reasoning_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Choice {
    message: Said,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct Said {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tool_calls: Vec<Asked>,
}

#[derive(Deserialize)]
struct Asked {
    id: String,
    function: AskedFunction,
}

#[derive(Deserialize)]
struct AskedFunction {
    name: String,
    #[serde(default)]
    arguments: String,
}

pub(super) async fn section_exchange(
    assistant: &Assistant,
    token: &str,
    messages: &[Message],
    kind: mash_app::core::insights::documents::ReportSectionKind,
    tokens: u32,
    tools: &[Tool],
    look: bool,
) -> Result<Turn, AppError> {
    let bytes = serde_json::to_vec(messages)
        .map_err(|_| AppError::internal("encode report conversation"))?;
    if bytes.len() > MAX_INPUT {
        return Err(AppError::usage(
            "The report conversation exceeded its size limit. Choose a smaller scope.",
        ));
    }
    let request = super::schema::Request::section(
        assistant,
        Completion {
            model: assistant.reflection_model(),
            messages,
            tools,
            tool_choice: if look { "auto" } else { "none" },
            stream: false,
            max_tokens: tokens,
            reasoning_effort: assistant.reasoning_effort,
        },
        kind,
    )?;
    send(assistant, token, &request, tokens).await
}

async fn send(
    assistant: &Assistant,
    token: &str,
    request: &super::schema::Request<'_>,
    tokens: u32,
) -> Result<Turn, AppError> {
    let client = crate::assistant::CLIENT
        .as_ref()
        .map_err(|_| AppError::configuration("The model client is unavailable."))?;
    let mut response = client
        .post(assistant.endpoint())
        .bearer_auth(token)
        .timeout(exchange_timeout(tokens))
        .json(request)
        .send()
        .await
        .map_err(|_| AppError::configuration("The model request failed. It was not retried."))?;
    match response.status().as_u16() {
        402 => return Err(AppError::configuration(NO_CREDITS)),
        200..=299 => {}
        400 | 404 | 422 => {
            return Err(AppError::configuration(
                "The model service refused the reflection request. It must support strict JSON Schema output together with tools and the configured reasoning and token allowance. Check the model and endpoint. Nothing was saved, and it was not retried.",
            ));
        }
        _ => {
            return Err(AppError::configuration(
                "The model service refused the request. Check the configured model and key.",
            ));
        }
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| {
        AppError::configuration("The model response was interrupted. It was not retried.")
    })? {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE {
            return Err(AppError::configuration(
                "The model response exceeded its size limit.",
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    turn(&bytes)
}

fn turn(bytes: &[u8]) -> Result<Turn, AppError> {
    let unreadable =
        || AppError::configuration("The model's reply was unreadable. It was not retried.");
    let response: Response = serde_json::from_slice(bytes).map_err(|_| unreadable())?;
    let [choice]: [Choice; 1] = response.choices.try_into().map_err(|_| unreadable())?;
    // Only counts and the completion status: never history, replies or reasoning text.
    tracing::info!(
        finish = choice.finish_reason.as_deref().unwrap_or("none"),
        prompt_tokens = response
            .usage
            .as_ref()
            .and_then(|usage| usage.prompt_tokens),
        completion_tokens = response
            .usage
            .as_ref()
            .and_then(|usage| usage.completion_tokens),
        reasoning_tokens = response
            .usage
            .as_ref()
            .and_then(|usage| usage.completion_tokens_details.as_ref())
            .and_then(|details| details.reasoning_tokens),
        text_chars = choice
            .message
            .content
            .as_ref()
            .map_or(0, |text| text.chars().count()),
        "reflection_model_reply"
    );
    if choice.finish_reason.as_deref() == Some("length") {
        return Err(AppError::configuration(CUT_OFF));
    }
    let calls = choice
        .message
        .tool_calls
        .into_iter()
        .map(|asked| Call {
            id: asked.id,
            r#type: "function",
            function: Function {
                name: asked.function.name,
                arguments: asked.function.arguments,
            },
        })
        .collect();
    let text = choice
        .message
        .content
        .filter(|text| !text.trim().is_empty());
    Ok(Turn { text, calls })
}

#[cfg(test)]
mod tests {
    #[test]
    fn reflection_timeout_scales_with_the_allowance_and_stays_bounded() {
        for (tokens, seconds) in [
            (1, 300),
            (24_000, 300),
            (32_000, 400),
            (100_000, 1250),
            (u32::MAX, 1250),
        ] {
            assert_eq!(super::exchange_timeout(tokens).as_secs(), seconds);
        }
    }

    #[test]
    fn cut_off_replies_log_usage_without_logging_content() {
        let (bytes, dispatcher) = mash_app::observability::test_support::capture();
        let response = br#"{"choices":[{"message":{"content":"private answer","reasoning":"private thinking"},"finish_reason":"length"}],"usage":{"prompt_tokens":1200,"completion_tokens":24000,"completion_tokens_details":{"reasoning_tokens":23900}}}"#;
        tracing::dispatcher::with_default(&dispatcher, || {
            assert!(super::turn(response).is_err());
        });
        let bytes = bytes.lock().unwrap();
        let log: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(log["fields"]["finish"], "length");
        assert_eq!(log["fields"]["prompt_tokens"], 1200);
        assert_eq!(log["fields"]["completion_tokens"], 24000);
        assert_eq!(log["fields"]["reasoning_tokens"], 23900);
        assert!(!String::from_utf8_lossy(&bytes).contains("private"));
    }

    #[test]
    fn missing_usage_stays_unknown_in_the_log() {
        let (bytes, dispatcher) = mash_app::observability::test_support::capture();
        tracing::dispatcher::with_default(&dispatcher, || {
            assert!(
                super::turn(
                    br#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}"#
                )
                .is_ok()
            );
        });
        let bytes = bytes.lock().unwrap();
        let log: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(log["fields"].get("completion_tokens").is_none());
        assert!(log["fields"].get("reasoning_tokens").is_none());
    }
}

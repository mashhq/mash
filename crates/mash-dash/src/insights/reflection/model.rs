//! Mashy's side of writing a reflection: what it is told, one exchange with
//! the model service, and reading its draft.
use crate::{
    AppError,
    assistant::{Call, Completion, Function, Message, Tool},
    config::Assistant,
};
use rig_core::completion::{AssistantContent, CompletionResponse, FinishReason};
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

/// One reply: text, or lookups the model asked for.
pub(super) struct Turn {
    pub(super) text: Option<String>,
    pub(super) calls: Vec<Call>,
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
    let schema = super::schema::section(kind)?;
    let response = crate::assistant::model_client::section(
        assistant,
        token,
        Completion {
            model: assistant.reflection_model(),
            messages,
            tools,
            tool_choice: if look { "auto" } else { "none" },
            stream: false,
            max_tokens: tokens,
            reasoning_effort: assistant.reasoning_effort,
        },
        schema,
        exchange_timeout(tokens),
        2 * MAX_INPUT,
        MAX_RESPONSE,
    )
    .await?;
    turn(&response)
}

fn turn(response: &CompletionResponse) -> Result<Turn, AppError> {
    let text = AssistantContent::concat_text(&response.choice);
    let finish = response.finish_reason();
    // Only counts and the completion status: never history, replies or reasoning text.
    tracing::info!(
        finish = if finish == Some(FinishReason::Length) {
            "length"
        } else {
            "other"
        },
        prompt_tokens = response.usage.input_tokens,
        completion_tokens = response.usage.output_tokens,
        reasoning_tokens = response.usage.reasoning_tokens,
        text_chars = text.chars().count(),
        "reflection_model_reply"
    );
    if finish == Some(FinishReason::Length) {
        return Err(AppError::configuration(CUT_OFF));
    }
    let calls = response
        .tool_calls()
        .map(|asked| Call {
            id: asked.id.to_string(),
            r#type: "function",
            function: Function {
                name: asked.function.name.to_string(),
                arguments: asked.function.raw_arguments(),
            },
        })
        .collect();
    let text = (!text.trim().is_empty()).then_some(text);
    Ok(Turn { text, calls })
}

#[cfg(test)]
mod tests {
    use rig_core::completion::{
        AssistantContent, CompletionResponse, FinishReason, Usage, message::Origin,
    };

    fn response(text: &str, usage: Usage, finish: FinishReason) -> CompletionResponse {
        CompletionResponse::new(
            vec![AssistantContent::text(text)],
            usage,
            Origin::new("openai.chat", "fixture", "fixture"),
            serde_json::Value::Null,
        )
        .with_finish_reason(finish)
    }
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
        let response = response(
            "private answer",
            Usage::new()
                .input_tokens(1200)
                .output_tokens(24000)
                .reasoning_tokens(23900),
            FinishReason::Length,
        );
        tracing::dispatcher::with_default(&dispatcher, || {
            assert!(super::turn(&response).is_err());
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
            assert!(super::turn(&response("ok", Usage::new(), FinishReason::Stop)).is_ok());
        });
        let bytes = bytes.lock().unwrap();
        let log: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(log["fields"].get("completion_tokens").is_none());
        assert!(log["fields"].get("reasoning_tokens").is_none());
    }
}

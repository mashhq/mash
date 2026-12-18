//! Mashy's side of writing a reflection: what it is told, one exchange with
//! the model service, and reading its draft.
use crate::{
    AppError,
    assistant::{Completion, Message, Tool},
    config::Assistant,
};
use std::time::Duration;

use mash_app::model::reflection::{MAX_INPUT, Turn, check_input, read_turn, section_schema};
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

pub(super) async fn section_exchange(
    assistant: &Assistant,
    token: &str,
    messages: &[Message],
    kind: mash_app::core::insights::documents::ReportSectionKind,
    tokens: u32,
    tools: &[Tool],
    look: bool,
) -> Result<Turn, AppError> {
    check_input(messages)?;
    let schema = section_schema(kind)?;
    let response = mash_app::model::section(
        assistant,
        token,
        Completion {
            model: assistant.reflection_model(),
            messages,
            tools,
            tool_choice: if look { "auto" } else { "none" },
            stream: false,
            max_tokens: tokens,
            reasoning: assistant.reasoning(),
        },
        schema,
        exchange_timeout(tokens),
        2 * MAX_INPUT,
        MAX_RESPONSE,
    )
    .await?;
    read_turn(&response)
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
            assert!(super::read_turn(&response).is_err());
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
            assert!(super::read_turn(&response("ok", Usage::new(), FinishReason::Stop)).is_ok());
        });
        let bytes = bytes.lock().unwrap();
        let log: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(log["fields"].get("completion_tokens").is_none());
        assert!(log["fields"].get("reasoning_tokens").is_none());
    }
}

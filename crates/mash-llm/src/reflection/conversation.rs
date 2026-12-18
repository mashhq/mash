//! One bounded conversation per section, shared by report writers.
use super::{correctable, draft_shaped, parse_lookup};
use crate::{Call, Function, Message};
use futures_util::future::BoxFuture;
use mash_model::AppError;
use mash_protocol::insights::document_sections::{Lookup, SectionResult};
use rig_core::completion::{AssistantContent, CompletionResponse, FinishReason};

#[cfg(test)]
#[path = "conversation_tests.rs"]
mod tests;

const CUT_OFF: &str = "Mashy ran out of room before finishing the reflection. Nothing was saved, and it was not retried.";

/// One fresh conversation shared by all sections of an automatic month.
#[derive(Default)]
pub enum FreshConversation {
    #[default]
    Available,
    Used,
}

/// One reply with its text and requested lookups.
pub struct Turn {
    pub text: Option<String>,
    pub calls: Vec<Call>,
}

pub fn read_turn(response: &CompletionResponse) -> Result<Turn, AppError> {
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

pub struct Allowance<'a> {
    pub tokens: u32,
    pub lookups: usize,
    pub fresh: Option<&'a mut FreshConversation>,
}

pub async fn write<S>(
    session: &S,
    opening: Vec<Message>,
    Allowance {
        tokens: allowance,
        lookups,
        fresh,
    }: Allowance<'_>,
    exchange: impl for<'a> Fn(&'a S, &'a [Message], u32, bool) -> BoxFuture<'a, Result<Turn, AppError>>,
    lookup: impl for<'a> Fn(&'a S, Lookup) -> BoxFuture<'a, Result<String, AppError>>,
    save: impl for<'a> Fn(&'a S, &'a str) -> BoxFuture<'a, Result<SectionResult, AppError>>,
) -> Result<SectionResult, AppError> {
    let mut messages = opening.clone();
    // Reserve a quarter for a possible fresh reply, then a third of the
    // remainder for correction. Charge the advertised maximum of every round.
    let fresh_tokens = if matches!(fresh.as_deref(), Some(FreshConversation::Available)) {
        allowance / 4
    } else {
        0
    };
    let allowance = allowance - fresh_tokens;
    let correction = allowance / 3;
    let mut remaining = allowance - correction;
    let mut used = 0;
    loop {
        let look = used < lookups && remaining > 2000;
        let tokens = if look { remaining / 2 } else { remaining };
        if tokens == 0 {
            return Err(AppError::configuration(
                "The section exhausted its token allowance. It was not retried.",
            ));
        }
        remaining -= tokens;
        let turn = exchange(session, &messages, tokens, look).await?;
        if turn.calls.is_empty() || !look {
            let text = turn.text.unwrap_or_default();
            match save(session, &text).await {
                Ok(saved) => return Ok(saved),
                Err(error) if correctable(&error) => {
                    messages.push(Message::text("assistant", text));
                    messages.push(Message::text(
                        "user",
                        format!(
                            "Correct these fields and return only the complete section JSON: {}",
                            error.error.message
                        ),
                    ));
                    let corrected = exchange(session, &messages, correction, false).await?;
                    let corrected = corrected.text.unwrap_or_default();
                    let text = if fresh_tokens > 0
                        && error.error.message.starts_with("Section draft:")
                        && !draft_shaped(&corrected)
                        && let Some(fresh) = fresh
                    {
                        *fresh = FreshConversation::Used;
                        exchange(session, &opening, fresh_tokens, false)
                            .await?
                            .text
                            .unwrap_or_default()
                    } else {
                        corrected
                    };
                    return save(session, &text).await;
                }
                Err(error) => return Err(error),
            }
        }
        messages.push(Message {
            role: "assistant",
            content: turn.text,
            tool_calls: turn.calls.clone(),
            tool_call_id: None,
        });
        for call in turn.calls {
            let answer = if used >= lookups {
                "No lookups remain. Write the section.".into()
            } else {
                used += 1;
                match parse_lookup(&call.function.name, &call.function.arguments) {
                    Ok(request) => lookup(session, request).await?,
                    Err(message) => message.into(),
                }
            };
            messages.push(Message {
                role: "tool",
                content: Some(answer),
                tool_calls: vec![],
                tool_call_id: Some(call.id),
            });
        }
    }
}

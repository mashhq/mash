//! Structured output as it arrives, on the same bounded single-attempt
//! transport. Text is untrusted; the observer must validate before display.
use super::{Endpoint, Failed, Failure, Limits, Message, Reply, Used};
use crate::{Accounting, AppError};
use futures_util::StreamExt;
use rig_core::completion::Usage;
use rig_core::streaming::{Item, StreamEvent};

#[cfg(test)]
mod tests;

pub async fn streamed(
    endpoint: &Endpoint<'_>,
    messages: &[Message],
    schema: schemars::Schema,
    limits: Limits,
    observe: &mut (dyn FnMut(&str) + Send),
) -> Result<Reply, Failed> {
    inner(endpoint, messages, schema, limits, observe)
        .await
        .map_err(|(failure, error, used)| Failed {
            failure,
            error,
            used,
        })
}

async fn inner(
    endpoint: &Endpoint<'_>,
    messages: &[Message],
    schema: schemars::Schema,
    limits: Limits,
    observe: &mut (dyn FnMut(&str) + Send),
) -> Result<Reply, (Failure, AppError, Option<Box<Used>>)> {
    let unanswered = |error| (Failure::Unanswered, error, None);
    let transport =
        crate::completion::transport(limits.timeout, limits.max_request, limits.max_response)
            .map_err(unanswered)?;
    let model =
        crate::completion::model(endpoint.base_url, endpoint.token, endpoint.model, transport);
    let request = super::request(endpoint, messages, schema, limits, true).map_err(unanswered)?;
    let mut stream = model
        .stream(request)
        .map_err(|error| super::failed(&error))?;
    while let Some(item) = stream.next().await {
        match item {
            Ok(Item::Event(StreamEvent::Text { text, .. })) => observe(&text),
            Ok(_) => {}
            Err(error) => {
                let mut failure = super::failed(&error);
                failure.2 = reported(&stream.partial().usage);
                return Err(failure);
            }
        }
    }
    // Keep any usage delivered before a malformed or interrupted end. The
    // caller's Meter settles it even when the response cannot be accepted.
    let partial = reported(&stream.partial().usage);
    let response = stream.finish().await.map_err(|error| {
        let mut failure = super::failed(&error);
        failure.2 = partial;
        failure
    })?;
    let accounting = accounting(&response.usage);
    super::completed(&response, accounting)
}

fn accounting(usage: &Usage) -> Accounting {
    Accounting {
        // This direct provider connection has no catalog pricing configured;
        // Rig's cost here is the provider's report, never a local estimate.
        charged_usd: usage
            .cost
            .filter(|cost| cost.total.is_finite() && cost.total >= 0.0)
            .map(|cost| cost.total),
        reasoning_tokens: usage.reasoning_tokens,
        cached_input_tokens: usage.cached_input_tokens,
    }
}

fn reported(usage: &Usage) -> Option<Box<Used>> {
    (usage.input_tokens.is_some() || usage.output_tokens.is_some() || usage.cost.is_some()).then(
        || {
            Box::new(Used {
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
                accounting: accounting(usage),
            })
        },
    )
}

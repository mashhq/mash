//! The annotator `chat_facets`, version 2, in two passes: a note for each
//! chapter from its own masked lines (`chapter`), then the chat's goal,
//! outcome, topics, summary and chapter titles from those notes alone
//! (`chat`). Each pass sends one request with a reply constrained by a
//! generated JSON Schema, checks it, and allows one correction naming the
//! fields that failed; nothing is retried, and what still fails is recorded
//! as failed with why. Version 1 read excerpts of the whole chat in one
//! request; its annotations stay readable, superseded.
use mash_app::model::{self, Endpoint, Failed, Limits, Message};
use serde::de::DeserializeOwned;
use std::time::Duration;

pub(crate) mod chapter;
pub(crate) mod chat;

/// Bumped whenever the instructions, the reply's schemas or what is read of
/// a chat changes: a new version is annotated anew, never in place.
pub(crate) const VERSION: u32 = 2;
/// Bytes of one request, the conversation and schema included.
const MAX_REQUEST: usize = 256 * 1024;
/// Bytes of one response, with the reasoning some services return beside it.
const MAX_RESPONSE: usize = 1024 * 1024;
/// How long one exchange may take.
const EXCHANGE: Duration = Duration::from_secs(180);

/// A digest of everything that decides what the model is asked in both
/// passes: kept with every note, annotation and run.
pub(crate) fn prompt_digest() -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(VERSION.to_string().as_bytes());
    for (instructions, schema) in [
        (chapter::INSTRUCTIONS, chapter::schema()),
        (chat::INSTRUCTIONS, chat::schema()),
    ] {
        hasher.update(instructions.as_bytes());
        hasher.update(
            serde_json::to_string(&schema)
                .unwrap_or_default()
                .as_bytes(),
        );
    }
    hasher.finalize().to_hex().to_string()
}

/// What one pass came to: what passed Mash's checks, or why it did not after
/// one correction; and the tokens the service reported.
pub(crate) struct Written<T> {
    pub(crate) outcome: Result<T, String>,
    pub(crate) input_tokens: Option<u64>,
    pub(crate) output_tokens: Option<u64>,
}

/// Ask once, check, and correct once. An error is a request that failed:
/// nothing is kept for it and it is not retried.
pub(crate) async fn exchange<D: DeserializeOwned, T>(
    endpoint: &Endpoint<'_>,
    max_tokens: u32,
    (instructions, schema): (&str, schemars::Schema),
    input: String,
    check: impl Fn(D) -> Result<T, String>,
) -> Result<Written<T>, Failed> {
    let limits = Limits {
        max_tokens,
        timeout: EXCHANGE,
        max_request: MAX_REQUEST,
        max_response: MAX_RESPONSE,
    };
    let mut messages = vec![
        Message::text("system", instructions.to_owned()),
        Message::text("user", input),
    ];
    let reply = model::structured(endpoint, &messages, schema.clone(), limits).await?;
    let mut written = Written {
        outcome: Err(String::new()),
        input_tokens: reply.input_tokens,
        output_tokens: reply.output_tokens,
    };
    let problems = match read(&reply.text).and_then(&check) {
        Ok(value) => {
            written.outcome = Ok(value);
            return Ok(written);
        }
        Err(problems) => problems,
    };
    messages.push(Message::text("assistant", reply.text));
    messages.push(Message::text(
        "user",
        format!(
            "Mash rejected these fields. Return the whole corrected JSON object only:\n{problems}"
        ),
    ));
    let corrected = model::structured(endpoint, &messages, schema, limits).await?;
    written.input_tokens = sum(written.input_tokens, corrected.input_tokens);
    written.output_tokens = sum(written.output_tokens, corrected.output_tokens);
    written.outcome = read(&corrected.text).and_then(check).map_err(|problems| {
        mash_app::shared::protocol::annotations::clip(
            &format!("The reply did not pass Mash's checks after one correction: {problems}"),
            900,
        )
    });
    Ok(written)
}

/// The reply as the schema's type, or what is wrong with it.
fn read<D: DeserializeOwned>(reply: &str) -> Result<D, String> {
    let mut deserializer = serde_json::Deserializer::from_str(reply.trim());
    let draft: D = serde_path_to_error::deserialize(&mut deserializer)
        .map_err(|error| format!("reply: {error}; return one JSON object matching the schema."))?;
    deserializer
        .end()
        .map_err(|_| "reply: return one JSON object and nothing else.".to_owned())?;
    Ok(draft)
}

fn sum(first: Option<u64>, second: Option<u64>) -> Option<u64> {
    match (first, second) {
        (Some(a), Some(b)) => Some(a.saturating_add(b)),
        (one, other) => one.or(other),
    }
}

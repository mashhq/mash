//! The annotator `chat_facets`, version 3, in two passes: a note for each
//! chapter from its own masked lines (`chapter`), then the chat's goal,
//! outcome, topics, summary and chapter titles from those notes alone
//! (`chat`). Each pass sends one request with a reply constrained by a
//! generated JSON Schema, checks it, and allows one correction naming the
//! fields that failed; nothing is retried, and what still fails is recorded
//! as failed with why. Version 1 read excerpts of the whole chat in one
//! request; its annotations stay readable, superseded. Version 3 judges an
//! outcome against what was asked, files chats a program ran as other and
//! lets claims rest on any note item.
use mash_app::model::{self, Endpoint, Failed, Limits};
use serde::de::DeserializeOwned;
use std::time::Duration;

pub(crate) mod chapter;
pub(crate) mod chat;
mod quote;

/// Bumped whenever the instructions, the reply's schemas or what is read of
/// a chat changes: a new version is annotated anew, never in place.
pub(crate) const VERSION: u32 = 3;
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
/// one correction; and the tokens the service reported, with what it spent.
pub(crate) struct Written<T> {
    pub(crate) outcome: Result<T, String>,
    pub(crate) input_tokens: Option<u64>,
    pub(crate) output_tokens: Option<u64>,
    pub(crate) spent: Spent,
}

/// What requests spent: their tokens, the amount the service charged for
/// those that reported one, and the tokens of those that did not, whose
/// cost can only be estimated from listed prices.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Spent {
    pub(crate) requests: u64,
    pub(crate) reasoning_tokens: u64,
    pub(crate) charged_usd: f64,
    pub(crate) uncharged_requests: u64,
    pub(crate) uncharged_input: u64,
    pub(crate) uncharged_output: u64,
}

impl Spent {
    pub(crate) fn of(reply: &model::Used) -> Self {
        let accounting = reply.accounting;
        let mut spent = Self {
            requests: 1,
            reasoning_tokens: accounting.reasoning_tokens.unwrap_or(0),
            ..Self::default()
        };
        if let Some(charged) = accounting.charged_usd {
            spent.charged_usd = charged;
        } else {
            spent.uncharged_requests = 1;
            spent.uncharged_input = reply.input_tokens.unwrap_or(0);
            spent.uncharged_output = reply.output_tokens.unwrap_or(0);
        }
        spent
    }

    pub(crate) fn add(&mut self, other: Self) {
        self.requests += other.requests;
        self.reasoning_tokens += other.reasoning_tokens;
        self.charged_usd += other.charged_usd;
        self.uncharged_requests += other.uncharged_requests;
        self.uncharged_input += other.uncharged_input;
        self.uncharged_output += other.uncharged_output;
    }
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
    let written = model::exchange(endpoint, limits, (instructions, schema), input, check).await?;
    let mut spent = Spent::default();
    for used in &written.used {
        spent.add(Spent::of(used));
    }
    Ok(Written {
        outcome: written.outcome,
        input_tokens: written.input_tokens,
        output_tokens: written.output_tokens,
        spent,
    })
}

/// Text as one plain line: each run of whitespace, line breaks included,
/// one space, and none around it. What a reply writes is kept this way.
pub(crate) fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What is wrong with a statement that stops short of a sentence's end, as
/// one cut off mid-sentence does. The schemas set no longest length, which
/// would have a service cut a reply off there; the checks name it instead.
pub(crate) fn unfinished(field: &str, statement: &str) -> Option<String> {
    let end = statement.trim_end_matches([')', '"', '\'', '\u{201d}', '\u{2019}']);
    (!end.ends_with(['.', '!', '?']))
        .then(|| format!("{field}.statement: write a whole sentence, ending with a full stop."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_kept_as_one_line_and_a_cut_off_statement_is_named() {
        assert_eq!(plain("The build\npassed."), "The build passed.");
        assert_eq!(plain("  two\t words \n"), "two words");
        assert_eq!(unfinished("summary[0]", "The build passed."), None);
        assert_eq!(
            unfinished("summary[0]", "The person said \"ship it.\""),
            None
        );
        assert!(unfinished("summary[0]", "The build passed and the").is_some());
    }
}

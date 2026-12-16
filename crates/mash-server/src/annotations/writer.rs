//! The annotator `chat_facets`, version 7, in two passes: a note for each
//! chapter from its own masked lines (`chapter`), then the chat's goal,
//! outcome, topics, summary and chapter titles from those notes and the
//! chat's last lines (`chat`, `ending`). Each pass sends one request with a reply constrained by a
//! generated JSON Schema, checks it, and allows one correction naming the
//! fields that failed; nothing is retried, and what still fails is recorded
//! as failed with why. Version 1 read excerpts of the whole chat in one
//! request; its annotations stay readable, superseded. Version 3 judges an
//! outcome against what was asked, files chats a program ran as other and
//! lets claims rest on any note item. Version 4 judges the outcome from the
//! chat's ending, citing the line that shows it, one event a note sentence;
//! version 5 asks the summary to cite sentences alone. Version 6 lets a
//! summary sentence cite the friction or choice it states, keeps the items
//! that show an outcome beside its ending line, cites a topic where it
//! shows, and holds friction and choices to the person's own. Version 7
//! keeps a plain question out of friction and choices, keeps a friction
//! statement to what its line shows, writes in English alone and never
//! says who the person is.
use mash_llm::spend::Meter;
use mash_llm::{self as model, Endpoint, Failed, Limits};
use mash_protocol::shared::protocol::annotations::STATEMENT;
use serde::de::DeserializeOwned;
use std::time::Duration;

pub(crate) mod chapter;
pub(crate) mod chat;
pub(crate) mod ending;
mod quote;
pub(crate) mod wording;

/// Bumped whenever the instructions, the reply's schemas or what is read of
/// a chat changes: a new version is annotated anew, never in place.
pub(crate) const VERSION: u32 = 7;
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

impl<T> Written<T> {
    /// The same exchange with what passed the checks read another way.
    pub(crate) fn map<U>(self, read: impl FnOnce(T) -> U) -> Written<U> {
        Written {
            outcome: self.outcome.map(read),
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            spent: self.spent,
        }
    }
}

pub(crate) use mash_llm::spend::Spent;

/// Where a pass's requests go and what they may spend: the service, the
/// meter of the work they belong to, the ceiling on any one reply and the
/// headroom each holds for reasoning beside its reply.
pub(crate) struct To<'a> {
    pub(crate) endpoint: Endpoint<'a>,
    pub(crate) meter: Option<&'a Meter>,
    pub(crate) max_reply_tokens: u32,
    pub(crate) reasoning_headroom: u32,
}

impl To<'_> {
    /// A request's reply allowance: its reply's `room` and the reasoning
    /// headroom, under the ceiling. Providers let a model reason past its
    /// budget, so the headroom, not the budget, keeps the reply's room;
    /// what a request can cost is held from this.
    pub(crate) fn allowance(&self, room: u64) -> u32 {
        u32::try_from(room.saturating_add(u64::from(self.reasoning_headroom)))
            .unwrap_or(u32::MAX)
            .min(self.max_reply_tokens)
    }
}

/// Ask once, check, and correct once, each request allowed its reply's
/// `room` and the reasoning limit. An error is a request that failed or was
/// not sent: nothing is kept for it and it is not retried.
pub(crate) async fn exchange<D: DeserializeOwned, T>(
    to: &To<'_>,
    room: u64,
    (instructions, schema): (&str, schemars::Schema),
    input: String,
    check: impl Fn(D) -> Result<T, String>,
) -> Result<Written<T>, Failed> {
    let limits = Limits {
        max_tokens: to.allowance(room),
        timeout: EXCHANGE,
        max_request: MAX_REQUEST,
        max_response: MAX_RESPONSE,
    };
    let written = model::exchange(
        &to.endpoint,
        limits,
        (instructions, schema),
        input,
        check,
        to.meter,
    )
    .await?;
    let spent = Spent::of_all(&written.used);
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

/// Characters a statement is fitted to; the checks allow one a little
/// longer ([`STATEMENT`]), when it has no clause to cut it at.
pub(crate) const FITTED: usize = 220;

/// A statement as one plain line in English alone, with its full stop, and
/// when it runs past [`FITTED`], its leading whole sentences that fit: a
/// statement that says more than one thing loses the rest rather than being
/// refused. One that cannot lose sentences so is kept whole up to
/// [`STATEMENT`]'s longest, and past it cut before its last clause that
/// starts within [`FITTED`], or else left for the check to name.
pub(crate) fn fitted(text: &str) -> String {
    let text = wording::finished(wording::untranslated(&plain(text)));
    if text.chars().count() <= FITTED {
        return text;
    }
    fit(&text)
}

/// A statement longer than [`FITTED`] fitted, as [`fitted`] says.
fn fit(text: &str) -> String {
    let leading = sentences(text)
        .scan(0, |end, sentence| {
            *end += sentence.len();
            Some(*end)
        })
        .take_while(|end| text[..*end].trim_end().chars().count() <= FITTED)
        .last()
        .map(|end| text[..end].trim_end().to_owned())
        .filter(|kept| kept.chars().count() >= SAYS_ENOUGH);
    if let Some(kept) = leading {
        return kept;
    }
    // A short opening ("Unclear.", "Done.") only restates a label: the
    // sentences after it stand for the statement.
    if let Some(first) = sentences(text).next()
        && first.len() < text.len()
        && first.trim_end().chars().count() < SAYS_ENOUGH
    {
        let rest = text[first.len()..].trim_start();
        return if rest.chars().count() <= FITTED {
            rest.to_owned()
        } else {
            fit(rest)
        };
    }
    if text.chars().count() <= STATEMENT.1 {
        return text.to_owned();
    }
    wording::clause_cut(text, FITTED).unwrap_or_else(|| text.to_owned())
}

/// Characters leading sentences must have to stand for a longer statement.
const SAYS_ENOUGH: usize = 20;

/// The sentences of plain text, each with the space after it: a sentence
/// ends at a full stop, question or exclamation mark followed by a space and
/// a capital letter or digit.
pub(crate) fn sentences(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let bytes = rest.as_bytes();
        let end = (1..bytes.len())
            .find(|&at| {
                matches!(bytes[at - 1], b'.' | b'!' | b'?')
                    && bytes[at] == b' '
                    && rest[at + 1..]
                        .chars()
                        .next()
                        .is_some_and(|next| next.is_uppercase() || next.is_ascii_digit())
            })
            .map_or(rest.len(), |at| at + 1);
        let (sentence, after) = rest.split_at(end);
        rest = after;
        Some(sentence)
    })
}

/// What is wrong with a statement that stops short of a sentence's end, as
/// one cut off mid-sentence does. The schemas set no longest length, which
/// would have a service cut a reply off there; the checks name it instead.
pub(crate) fn unfinished(field: &str, statement: &str) -> Option<String> {
    let end = statement.trim_end_matches([')', '"', '\'', '\u{201d}', '\u{2019}']);
    (!end.ends_with(['.', '!', '?']) || wording::dangling(end)).then(|| {
        let tail: String = statement
            .chars()
            .rev()
            .take(30)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!(
            "{field}.statement: write a whole sentence, ending with a full stop; this one ends {tail:?}."
        )
    })
}

/// What is wrong with a statement's words, one a line: text in another
/// language, and anyone's gender.
pub(crate) fn misworded(field: &str, statement: &str) -> Vec<String> {
    wording::not_english(field, statement)
        .into_iter()
        .chain(wording::gendered(field, statement))
        .collect()
}

/// What is wrong with a statement that carries a reference of the input
/// (`m3`, `e2`, `c1.s2`) or leftover reply text, which no reader can follow.
pub(crate) fn stray(field: &str, statement: &str) -> Option<String> {
    let reference = |token: &str| {
        let bracketed = token.starts_with(['(', '[']) || token.ends_with([')', ']']);
        let word = token.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        let numbered = |rest: &str| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit());
        let line = word
            .strip_prefix(['m', 'e'])
            .is_some_and(|rest| bracketed && numbered(rest));
        let item = word.strip_prefix('c').is_some_and(|rest| {
            rest.split_once('.').is_some_and(|(chapter, item)| {
                numbered(chapter)
                    && item.len() > 1
                    && item.starts_with(['s', 'f', 'k'])
                    && numbered(&item[1..])
            })
        });
        line || item
    };
    (statement.contains(['{', '}']) || statement.split_whitespace().any(reference)).then(|| {
        format!("{field}.statement: write the sentence alone, without references such as (m3) or other reply text.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_or_reply_text_left_in_a_statement_is_named() {
        assert!(stray("summary[0]", "The person asked for the export (m3).").is_some());
        assert!(stray("summary[0]", "The agent fixed it [m12, m14].").is_some());
        assert!(stray("summary[0]", "The release passed, per c2.s1.").is_some());
        assert!(stray("summary[0]", "The agent wrote {\"line\": 3}.").is_some());
        assert_eq!(
            stray(
                "summary[0]",
                "The person moved to an M1 laptop with e5 models."
            ),
            None
        );
        assert_eq!(
            stray("summary[0]", "The e2e tests passed on m4 machines."),
            None
        );
    }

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
        assert!(unfinished("summary[0]", "The group examined how versions of the.").is_some());
        // A sentence missing only its full stop is given one.
        assert_eq!(fitted("The build passed"), "The build passed.");
    }

    #[test]
    fn an_overlong_statement_keeps_its_leading_sentences_that_fit() {
        let first = "The person asked for a quieter settings page with fewer controls.";
        let second = format!("The agent then {}.", "rewrote the page again ".repeat(8));
        let long = format!("{first} {second}");
        assert!(long.chars().count() > FITTED);
        assert_eq!(fitted(&long), first);
        // One long sentence is left whole, for the check to name.
        assert_eq!(fitted(&second), plain(&second));
        assert_eq!(fitted(" The build\npassed. "), "The build passed.");
        // A short opening is left out; the rest is kept whole when a little
        // long and cut at a clause when longer.
        let opened = format!(
            "Unclear. The agent {}twice.",
            "moved the connectors again ".repeat(8)
        );
        assert_eq!(
            fitted(&opened),
            format!(
                "The agent {}twice.",
                "moved the connectors again ".repeat(8)
            )
        );
        let longer = format!(
            "Done. The agent {}, and all tests passed {}.",
            "moved the connectors again ".repeat(6),
            "on the second run of the slow suite".repeat(3)
        );
        assert!(longer.chars().count() > STATEMENT.1);
        assert_eq!(
            fitted(&longer),
            format!(
                "The agent {}.",
                "moved the connectors again ".repeat(6).trim_end()
            )
        );
        // A full stop inside a version or a name does not end a sentence.
        let parts: Vec<&str> = sentences("It moved to v1.2 today. 3 tests passed. done.").collect();
        assert_eq!(parts, ["It moved to v1.2 today. ", "3 tests passed. done."]);
    }
}

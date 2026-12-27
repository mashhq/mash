//! One structured request whose reply Mash checks, with one correction:
//! ask once, and when the reply fails the caller's checks, send it back
//! once naming what failed. Nothing is retried; a failed request is an
//! error for the caller, and a reply that still fails is reported as such.
//! Work run within limits holds each request's worst case on its meter
//! before it is sent, and sends nothing the meter refuses.
use super::spend::{self, Meter, Spent, Worst};
use super::{Accounting, Endpoint, Failed, Failure, Limits, Message, Reply, structured};
use serde::de::DeserializeOwned;

#[cfg(test)]
mod stream_tests;

/// Raw structured-output deltas. None starts/replaces a draft or clears a
/// failed exchange. Consumers must check complete parts before rendering.
pub type Observe<'a> = dyn FnMut(Option<&str>) + Send + 'a;

/// What one exchange came to: what passed the checks, or why it did not
/// after one correction; and the tokens the service reported.
pub struct Written<T> {
    pub outcome: Result<T, String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// Requests sent: one, or two with the correction.
    pub requests: u32,
    /// What each request used, as the service reported it.
    pub used: Vec<Used>,
}

/// What one request used: its tokens, and what the service said it charged
/// and reasoned, where it said so.
#[derive(Debug, Clone, Copy)]
pub struct Used {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub accounting: Accounting,
}

impl Used {
    fn of(reply: &Reply) -> Self {
        Self {
            input_tokens: reply.input_tokens,
            output_tokens: reply.output_tokens,
            accounting: reply.accounting,
        }
    }
}

/// One request, sent only when `meter` (if any) holds its worst case: its
/// messages and schema as input and its whole reply allowance. What it
/// used is settled on the meter, a reply cut off at its length included.
async fn metered(
    endpoint: &Endpoint<'_>,
    messages: &[Message],
    schema: &schemars::Schema,
    limits: Limits,
    meter: Option<&Meter>,
    observe: &mut Option<&mut Observe<'_>>,
) -> Result<Reply, Failed> {
    let ticket = match meter {
        Some(meter) => {
            let characters: usize = messages
                .iter()
                .map(|message| message.content.as_ref().map_or(0, String::len))
                .sum::<usize>()
                + serde_json::to_string(schema).map_or(0, |schema| schema.len());
            let input = spend::input_tokens(spend::count(characters));
            let worst = Worst::of(input, u64::from(limits.max_tokens), meter.pricing());
            Some(meter.admit(worst).map_err(|_| Failed {
                failure: Failure::Limit,
                error: crate::AppError::configuration(
                    "This request was not sent: it could have passed what the work may spend.",
                ),
                used: None,
            })?)
        }
        None => None,
    };
    let reply = if let Some(observe) = observe.as_mut() {
        observe(None);
        crate::structured_stream(endpoint, messages, schema.clone(), limits, &mut |text| {
            observe(Some(text));
        })
        .await
    } else {
        structured(endpoint, messages, schema.clone(), limits).await
    };
    if let Some(ticket) = ticket {
        let used = match &reply {
            Ok(reply) => Some(Used::of(reply)),
            Err(failed) => failed.used.as_deref().copied(),
        };
        match used {
            Some(used) => ticket.settle(Spent::of(&used)),
            None => drop(ticket),
        }
    }
    reply
}

/// Ask once, check, and correct once; within `meter`'s limits, when given.
pub async fn exchange<D: DeserializeOwned, T>(
    endpoint: &Endpoint<'_>,
    limits: Limits,
    (instructions, schema): (&str, schemars::Schema),
    input: String,
    check: impl Fn(D) -> Result<T, String>,
    meter: Option<&Meter>,
) -> Result<Written<T>, Failed> {
    exchange_inner(
        endpoint,
        limits,
        (instructions, schema),
        input,
        check,
        meter,
        None,
    )
    .await
}

/// The same checked, metered exchange with live structured text. A rejected
/// first draft is cleared before the single correction, and an unsuccessful
/// exchange clears any partial output before returning.
pub async fn exchange_with_progress<D: DeserializeOwned, T>(
    endpoint: &Endpoint<'_>,
    limits: Limits,
    prompt: (&str, schemars::Schema),
    input: String,
    check: impl Fn(D) -> Result<T, String>,
    meter: Option<&Meter>,
    observe: &mut Observe<'_>,
) -> Result<Written<T>, Failed> {
    let result = exchange_inner(
        endpoint,
        limits,
        prompt,
        input,
        check,
        meter,
        Some(&mut *observe),
    )
    .await;
    if !result.as_ref().is_ok_and(|written| written.outcome.is_ok()) {
        observe(None);
    }
    result
}

async fn exchange_inner<D: DeserializeOwned, T>(
    endpoint: &Endpoint<'_>,
    limits: Limits,
    (instructions, schema): (&str, schemars::Schema),
    input: String,
    check: impl Fn(D) -> Result<T, String>,
    meter: Option<&Meter>,
    mut observe: Option<&mut Observe<'_>>,
) -> Result<Written<T>, Failed> {
    let mut messages = vec![
        Message::text("system", instructions.to_owned()),
        Message::text("user", input),
    ];
    let reply = metered(endpoint, &messages, &schema, limits, meter, &mut observe).await?;
    let mut written = Written {
        outcome: Err(String::new()),
        input_tokens: reply.input_tokens,
        output_tokens: reply.output_tokens,
        requests: 1,
        used: vec![Used::of(&reply)],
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
    let corrected = metered(endpoint, &messages, &schema, limits, meter, &mut observe).await?;
    written.requests = 2;
    written.used.push(Used::of(&corrected));
    written.input_tokens = sum(written.input_tokens, corrected.input_tokens);
    written.output_tokens = sum(written.output_tokens, corrected.output_tokens);
    written.outcome = read(&corrected.text).and_then(check).map_err(|problems| {
        clip(
            &format!("The reply did not pass Mash's checks after one correction: {problems}"),
            900,
        )
    });
    Ok(written)
}

/// The reply as the schema's type, or what is wrong with it. A raw control
/// character, which JSON allows in no string, is read as a space: between
/// values it is whitespace either way, and every text is one line.
fn read<D: DeserializeOwned>(reply: &str) -> Result<D, String> {
    let spaced: String = reply
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let mut deserializer = serde_json::Deserializer::from_str(spaced.trim());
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

#[cfg(test)]
mod tests {
    use super::read;

    #[derive(serde::Deserialize)]
    struct Line {
        statement: String,
    }

    #[test]
    fn a_reply_with_a_raw_line_break_in_a_string_is_read() {
        let line: Line = read("{\"statement\": \"The build\npassed.\"}\n").unwrap();
        assert_eq!(line.statement, "The build passed.");
        assert!(read::<Line>("{\"statement\": 1}").is_err());
        assert!(read::<Line>("{\"statement\": \"a\"} trailing").is_err());
    }
}

/// Clip  to at most  characters, marking the cut with an
/// ellipsis. (Moved here from the removed annotation protocol module,
/// whose writer used it for the same purpose.)
fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

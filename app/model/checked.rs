//! One structured request whose reply Mash checks, with one correction:
//! ask once, and when the reply fails the caller's checks, send it back
//! once naming what failed. Nothing is retried; a failed request is an
//! error for the caller, and a reply that still fails is reported as such.
use super::{Accounting, Endpoint, Failed, Limits, Message, Reply, structured};
use serde::de::DeserializeOwned;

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

/// Ask once, check, and correct once.
pub async fn exchange<D: DeserializeOwned, T>(
    endpoint: &Endpoint<'_>,
    limits: Limits,
    (instructions, schema): (&str, schemars::Schema),
    input: String,
    check: impl Fn(D) -> Result<T, String>,
) -> Result<Written<T>, Failed> {
    let mut messages = vec![
        Message::text("system", instructions.to_owned()),
        Message::text("user", input),
    ];
    let reply = structured(endpoint, &messages, schema.clone(), limits).await?;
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
    let corrected = structured(endpoint, &messages, schema, limits).await?;
    written.requests = 2;
    written.used.push(Used::of(&corrected));
    written.input_tokens = sum(written.input_tokens, corrected.input_tokens);
    written.output_tokens = sum(written.output_tokens, corrected.output_tokens);
    written.outcome = read(&corrected.text).and_then(check).map_err(|problems| {
        crate::shared::protocol::annotations::clip(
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

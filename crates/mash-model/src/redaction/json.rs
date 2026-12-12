//! Credential masking for text that is one JSON document, such as a Codex
//! tool item serialized into a message. Detection still reads the serialized
//! text, so a credential split between a key and its value, or over several
//! strings, is found as it always was. The replacements are made inside each
//! string literal's decoded value, which is then encoded again, so the
//! document keeps its shape: the same keys, nesting, numbers and literals.
//! A literal that is itself a JSON document is masked the same way.
use super::detection::{MARKER, masked, merge, ranges};
use std::ops::Range;

/// `raw` masked over `found`, or `None` when `raw` is not a JSON object or
/// array (plain text keeps the plain replacement).
pub(super) fn document(raw: &str, found: &[Range<usize>]) -> Option<String> {
    if !raw.trim_start().starts_with(['{', '['])
        || serde_json::from_str::<serde::de::IgnoredAny>(raw).is_err()
    {
        return None;
    }
    let mut output = String::with_capacity(raw.len());
    let mut cursor = 0;
    for literal in literals(raw) {
        output.push_str(raw.get(cursor..literal.content.start)?);
        output.push_str(&literal_masked(
            raw.get(literal.content.clone())?,
            &literal,
            found,
        ));
        cursor = literal.content.end;
    }
    output.push_str(raw.get(cursor..)?);
    Some(output)
}

/// One string literal: its content between the quotes, still escaped.
struct Literal {
    content: Range<usize>,
    /// An object key. A key is masked only by a credential found starting
    /// inside it, never by one that runs on into it from an earlier value.
    key: bool,
}

/// Every string literal of a document already known to be valid JSON.
fn literals(raw: &str) -> Vec<Literal> {
    let bytes = raw.as_bytes();
    let mut literals = Vec::new();
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        index += 1;
        if byte != b'"' {
            continue;
        }
        let start = index;
        while let Some(&byte) = bytes.get(index) {
            if byte == b'"' {
                break;
            }
            index += if byte == b'\\' { 2 } else { 1 };
        }
        let end = index.min(bytes.len());
        index = end + 1;
        let key = bytes
            .get(index..)
            .and_then(|rest| rest.iter().find(|byte| !byte.is_ascii_whitespace()))
            == Some(&b':');
        literals.push(Literal {
            content: start..end,
            key,
        });
    }
    literals
}

/// One literal's escaped content, masked. What the serialized ranges cover is
/// carried onto the decoded value, a whole character or escape at a time, and
/// joined with what detection finds in the decoded value itself, which an
/// escape can hide from the serialized form (`\u0000ghp_…`).
fn literal_masked(content: &str, literal: &Literal, found: &[Range<usize>]) -> String {
    let Range { start, end } = literal.content;
    let reach: Vec<Range<usize>> = found
        .iter()
        .filter(|range| range.start < end && range.end > start)
        .filter(|range| !literal.key || (start..end).contains(&range.start))
        .map(|range| range.start.max(start) - start..range.end.min(end) - start)
        .collect();
    // Without an escape, detection already read this value as it is.
    if reach.is_empty() && !content.contains('\\') {
        return content.to_owned();
    }
    let mut decoded = String::with_capacity(content.len());
    let mut covered = Vec::new();
    for unit in units(content) {
        let at = decoded.len();
        let Some(text) = content.get(unit.clone()) else {
            return MARKER.to_owned();
        };
        if text.starts_with('\\') {
            let Ok(character) = serde_json::from_str::<String>(&format!("\"{text}\"")) else {
                return MARKER.to_owned();
            };
            decoded.push_str(&character);
        } else {
            decoded.push_str(text);
        }
        if reach
            .iter()
            .any(|range| range.start < unit.end && range.end > unit.start)
        {
            covered.push(at..decoded.len());
        }
    }
    covered.extend(ranges(&decoded));
    let safe = masked(&decoded, &merge(covered));
    if safe == decoded {
        return content.to_owned();
    }
    let quoted = serde_json::to_string(&safe).unwrap_or_else(|_| format!("\"{MARKER}\""));
    quoted
        .get(1..quoted.len() - 1)
        .map_or_else(|| MARKER.to_owned(), str::to_owned)
}

/// The units of escaped literal content: one character, one escape, or one
/// escaped surrogate pair, so a masked span never splits an escape.
fn units(content: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let bytes = content.as_bytes();
    let mut index = 0;
    std::iter::from_fn(move || {
        let start = index;
        let length = match bytes.get(index)? {
            b'\\' if bytes.get(index + 1) == Some(&b'u') => {
                let paired = content
                    .get(index + 2..index + 6)
                    .and_then(|hex| u16::from_str_radix(hex, 16).ok())
                    .is_some_and(|high| (0xD800..0xDC00).contains(&high))
                    && content.get(index + 6..index + 8) == Some("\\u");
                if paired { 12 } else { 6 }
            }
            b'\\' => 2,
            _ => content
                .get(index..)
                .and_then(|rest| rest.chars().next())
                .map_or(1, char::len_utf8),
        };
        index = (index + length).min(bytes.len());
        Some(start..index)
    })
}

#[cfg(test)]
mod tests;

//! Candidate lines: short instructions, excluding pastes and quoted/code lines.
use super::{Result, Work};
use crate::insights::analysis::{prepare::python::space, topics::unicode};

pub(super) fn visit<'a>(
    text: &'a str,
    work: &Work<'_>,
    mut found: impl FnMut(&'a str) -> Result<()>,
) -> Result<()> {
    let mut start = 0;
    for (count, (index, ch)) in text.char_indices().enumerate() {
        if count % 1024 == 0 {
            work.check()?;
        }
        if matches!(
            ch,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        ) {
            if let Some(line) = candidate(&text[start..index], work)? {
                found(line)?;
            }
            start = index + ch.len_utf8();
        }
    }
    if let Some(line) = candidate(&text[start..], work)? {
        found(line)?;
    }
    Ok(())
}

fn candidate<'a>(raw: &'a str, work: &Work<'_>) -> Result<Option<&'a str>> {
    let mut first = None;
    let mut last = (0, 0);
    for (position, (index, ch)) in raw.char_indices().enumerate() {
        if position % 1024 == 0 {
            work.check()?;
        }
        if !space(ch) {
            first.get_or_insert((index, position));
            last = (index + ch.len_utf8(), position);
        }
    }
    let Some((start, position)) = first else {
        return Ok(None);
    };
    if !(20..=280).contains(&(last.1 - position + 1)) {
        return Ok(None);
    }
    let line = &raw[start..last.0];
    if ["```", "~~~", ">", "$ "]
        .iter()
        .any(|prefix| line.starts_with(prefix))
        || line.split(space).filter(|word| !word.is_empty()).count() < 3
    {
        return Ok(None);
    }
    Ok(Some(line))
}

pub(super) fn normalized(line: &str, work: &Work<'_>) -> Result<String> {
    let joined = line
        .split(space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Ok(unicode::casefold(&joined, work)?)
}

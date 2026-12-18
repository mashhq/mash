//! Released whitespace/lowercase/punctuation comparison, never casefold.
use super::{Result, Work};
use crate::insights::analysis::{prepare::python::space, topics::unicode};

pub(super) fn normalized(text: &str, work: &Work<'_>) -> Result<String> {
    work.allocation(text.len().saturating_mul(16).saturating_add(4096))?;
    let mut joined = String::new();
    joined
        .try_reserve_exact(text.len())
        .map_err(|_| super::topics::Error::Budget)?;
    for (index, word) in text
        .split(space)
        .filter(|word| !word.is_empty())
        .enumerate()
    {
        work.check()?;
        if index != 0 {
            joined.push(' ');
        }
        joined.push_str(word);
    }
    let child = Work {
        max_bytes: work
            .max_bytes
            .checked_sub(joined.capacity())
            .ok_or(super::topics::Error::Budget)?,
        ..*work
    };
    let mut lower = unicode::lower(&joined, &child)?;
    lower.truncate(lower.trim_end_matches(['?', '.', '!', ' ']).len());
    Ok(lower)
}

pub(super) fn subset(incoming: &[String], held: &[String], work: &Work<'_>) -> Result<bool> {
    for phrase in incoming {
        let wanted = normalized(phrase, work)?;
        let child = Work {
            max_bytes: work
                .max_bytes
                .checked_sub(wanted.capacity())
                .ok_or(super::topics::Error::Budget)?,
            ..*work
        };
        let mut found = false;
        for phrase in held {
            if normalized(phrase, &child)? == wanted {
                found = true;
                break;
            }
        }
        if !found {
            return Ok(false);
        }
    }
    Ok(true)
}

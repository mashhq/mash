//! Linear literal matching with the existing audited Python3.12 case classes.
use super::{Error, LookupResult, MAX_MESSAGES, Ordered, Result, Work, remaining, window};
use crate::insights::analysis::prepare::phrases::canonical as literal_case;
use mash_model::role::Role;
use mash_protocol::insights::document_sections::Speaker;

struct Pattern {
    characters: [char; 200],
    prefix: [usize; 200],
    len: usize,
}
impl Pattern {
    fn new(query: &str, work: &Work<'_>) -> Result<Self> {
        work.allocation(size_of::<Self>())?;
        let mut value = Self {
            characters: ['\0'; 200],
            prefix: [0; 200],
            len: 0,
        };
        for ch in query.chars() {
            work.check()?;
            let slot = value
                .characters
                .get_mut(value.len)
                .ok_or(Error::InvalidRequest)?;
            *slot = literal_case(ch);
            value.len += 1;
        }
        if value.len == 0 {
            return Err(Error::InvalidRequest);
        }
        for index in 1..value.len {
            work.check()?;
            let mut matched = value.prefix[index - 1];
            while matched > 0 && value.characters[index] != value.characters[matched] {
                work.check()?;
                matched = value.prefix[matched - 1];
            }
            if value.characters[index] == value.characters[matched] {
                matched += 1;
            }
            value.prefix[index] = matched;
        }
        Ok(value)
    }
    fn first(&self, text: &str, work: &Work<'_>) -> Result<Option<usize>> {
        let mut matched = 0;
        for (index, ch) in text.chars().enumerate() {
            work.check()?;
            let ch = literal_case(ch);
            while matched > 0 && ch != self.characters[matched] {
                work.check()?;
                matched = self.prefix[matched - 1];
            }
            if ch == self.characters[matched] {
                matched += 1;
            }
            if matched == self.len {
                return Ok(Some(index + 1 - self.len));
            }
        }
        Ok(None)
    }
}

pub(super) fn search(
    rows: &Ordered<'_, '_>,
    query: &str,
    by: Option<Speaker>,
    work: &Work<'_>,
) -> Result<LookupResult> {
    let pattern = Pattern::new(query, work)?;
    let child = remaining(work, size_of::<Pattern>())?;
    let role = by.map(|by| match by {
        Speaker::Reader => Role::User,
        Speaker::Agent => Role::Assistant,
    });
    let mut answer = window::empty(&child)?;
    for message in rows.values() {
        child.check()?;
        if role.as_ref().is_some_and(|role| *role != message.row.role) {
            continue;
        }
        let Some(anchor) = pattern.first(message.content, &child)? else {
            continue;
        };
        if answer.messages.len() == MAX_MESSAGES {
            answer.more = true;
            break;
        }
        window::append(&mut answer, message, anchor, &child)?;
    }
    Ok(answer)
}

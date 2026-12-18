//! Concrete owned capacities and the released Pydantic query/identifier bounds.
use super::{Error, Lookup, LookupResult, Request, Result, Work, reflection};
use reflection::context_size::Size;

pub(in crate::insights::reflection) fn request_bytes(
    value: &Request,
    work: &Work<'_>,
) -> Result<usize> {
    let mut size = Size::new(size_of::<Request>(), work)?;
    size.string(&value.expected_source_revision)?;
    size.string(&value.expected_history_fingerprint)?;
    match &value.lookup {
        Lookup::ReadChat {
            source_id,
            chat_id,
            message_id,
        } => {
            size.string(source_id)?;
            size.string(chat_id)?;
            size.optional(message_id.as_ref())?;
        }
        Lookup::Search { query, .. } => size.string(query)?,
    }
    Ok(size.bytes)
}

pub(in crate::insights::reflection) fn response_bytes(
    value: &LookupResult,
    work: &Work<'_>,
) -> Result<usize> {
    let mut size = Size::new(size_of::<LookupResult>(), work)?;
    size.vector(&value.messages)?;
    for message in &value.messages {
        work.check()?;
        for text in [
            &message.source_id,
            &message.chat_id,
            &message.message_id,
            &message.text,
        ] {
            size.string(text)?;
        }
    }
    Ok(size.bytes)
}

fn identifier(text: &str) -> Result<()> {
    if !(1..=1024).contains(&text.chars().take(1025).count()) {
        return Err(Error::InvalidRequest);
    }
    Ok(())
}

pub(super) fn validate(value: &mut Lookup, work: &Work<'_>) -> Result<()> {
    work.check()?;
    match value {
        Lookup::ReadChat {
            source_id,
            chat_id,
            message_id,
        } => {
            identifier(source_id)?;
            identifier(chat_id)?;
            if let Some(id) = message_id {
                identifier(id)?;
            }
        }
        Lookup::Search { query, .. } => {
            // Pydantic's Rust string constraint uses Unicode White_Space,
            // unlike Python str.strip it retains U+001C through U+001F.
            let mut first = None;
            let mut last = (0usize, 0usize);
            for (scalar, (byte, ch)) in query.char_indices().enumerate() {
                if scalar % 1024 == 0 {
                    work.check()?;
                }
                if !ch.is_whitespace() {
                    first.get_or_insert((byte, scalar));
                    last = (byte + ch.len_utf8(), scalar);
                }
            }
            let Some((start, scalar)) = first else {
                return Err(Error::InvalidRequest);
            };
            if last.1 - scalar + 1 > 200 {
                return Err(Error::InvalidRequest);
            }
            query.truncate(last.0);
            drop(query.drain(..start));
        }
    }
    Ok(())
}

//! Actual retained capacities coexist with file serialization and source history.
use super::{StorageError as Error, StorageResult as Result, Work};
use crate::insights::reflection::{checks, context_size::Size, sections};
use mash_protocol::insights::document_sections::{Draft, Provenance, Saved};

pub(super) fn provenance(value: &Provenance, work: &Work<'_>) -> Result<usize> {
    let mut size = Size::new(size_of::<Provenance>(), work)?;
    for text in [
        &value.period.start,
        &value.period.end,
        &value.period.time_zone,
        &value.source_revision,
        &value.generated_at,
    ] {
        size.string(text)?;
    }
    size.optional(value.generated_by.agent.as_ref())?;
    size.optional(value.generated_by.model.as_ref())?;
    Ok(size.bytes)
}

pub(in super::super) fn saved(value: &mut Saved, work: &Work<'_>) -> Result<usize> {
    let mut size = Size::new(size_of::<Saved>(), work)?;
    for text in [
        &value.scope_key,
        &value.history_fingerprint,
        &value.provenance.period.start,
        &value.provenance.period.end,
        &value.provenance.period.time_zone,
        &value.provenance.source_revision,
        &value.provenance.generated_at,
    ] {
        size.string(text)?;
    }
    size.optional(value.provenance.generated_by.agent.as_ref())?;
    size.optional(value.provenance.generated_by.model.as_ref())?;
    size.optional(value.memory_fingerprint.as_ref())?;
    size.vector(&value.chats)?;
    for chat in &value.chats {
        size.string(&chat.source_id)?;
        size.string(&chat.chat_id)?;
    }
    size.vector(&value.records)?;
    for record in &value.records {
        size.string(&record.source_id)?;
        size.string(&record.record_id)?;
    }
    // Admission precedes the small provenance clone. All prose moves through
    // the existing reflection capacity walker, avoiding a second schema walker.
    work.allocation(size.bytes.saturating_mul(2))?;
    let kind = value.content.kind();
    let draft = std::mem::replace(
        &mut value.content,
        Draft::TimePattern {
            time_pattern: None,
            time_pattern_icon: None,
        },
    );
    let writeup = sections::as_writeup(draft, value.provenance.clone());
    let written = checks::writeup_bytes(&writeup, work);
    value.content = sections::split(writeup)
        .into_iter()
        .find(|draft| draft.kind() == kind)
        .ok_or(Error::Invalid("The section kind is unsupported."))?;
    // Conservatively count provenance twice during the temporary envelope.
    size.add(written?.saturating_sub(size_of_val(&value.content)))?;
    Ok(size.bytes)
}

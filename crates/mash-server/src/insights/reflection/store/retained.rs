//! Concrete owned capacities, with embedded shared-model headers counted once.
use super::super::{
    checks,
    context_size::{self, Size},
};
use super::{
    KeptScores, RecordRef, Result, SavedFacts, SavedReflection, SavedScores, Scope, StaleWriteup,
    Store, Work, topics,
};
use mash_protocol::insights::reflection::{Context, Period, Pushback, Writeup};

fn period(value: &Period, size: &mut Size<'_, '_>) -> Result<()> {
    size.string(&value.start)?;
    size.string(&value.end)?;
    size.string(&value.time_zone)?;
    Ok(())
}
fn nodes(values: Option<&Vec<String>>, size: &mut Size<'_, '_>) -> Result<()> {
    if let Some(values) = values {
        size.strings(values)?;
    }
    Ok(())
}
fn heap(total: usize, inline: usize) -> Result<usize> {
    total
        .checked_sub(inline)
        .ok_or_else(|| topics::Error::Budget.into())
}
fn writeup(value: &Writeup, work: &Work<'_>, size: &mut Size<'_, '_>) -> Result<()> {
    size.add(heap(
        checks::writeup_bytes(value, work)?,
        size_of::<Writeup>(),
    )?)?;
    Ok(())
}
fn pushback(value: &Pushback, size: &mut Size<'_, '_>) -> Result<()> {
    size.string(&value.model)?;
    size.string(&value.scorer)?;
    size.vector(&value.scores)?;
    for score in &value.scores {
        size.reference(&score.reference)?;
        size.optional(score.input.as_ref())?;
    }
    Ok(())
}

impl Scope {
    /// Includes this Scope's inline header and every actual owned capacity.
    pub(in super::super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = Size::new(size_of::<Self>(), work)?;
        for values in [
            &self.agents,
            &self.exporters,
            &self.nodes,
            &self.projects,
            &self.sources,
            &self.subjects,
            &self.topics,
        ] {
            nodes(values.as_ref(), &mut size)?;
        }
        Ok(size.bytes)
    }
}
impl Store {
    /// Includes the handle, its path and owned scope, but no file result or lock.
    pub(in super::super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = Size::new(size_of::<Self>(), work)?;
        size.add(self.directory.capacity())?;
        if let Some(scope) = &self.scope {
            size.add(heap(scope.retained_bytes(work)?, size_of::<Scope>())?)?;
        }
        Ok(size.bytes)
    }
}
impl SavedReflection {
    /// Includes this envelope's inline header, counting embedded Writeup once.
    pub(in super::super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = Size::new(size_of::<Self>(), work)?;
        period(&self.period, &mut size)?;
        nodes(self.nodes.as_ref(), &mut size)?;
        for text in [
            &self.history_fingerprint,
            &self.source_revision,
            &self.saved_at,
        ] {
            size.string(text)?;
        }
        size.optional(self.month_fingerprint.as_ref())?;
        size.optional(self.memory_fingerprint.as_ref())?;
        size.vector(&self.chats)?;
        for chat in &self.chats {
            size.string(&chat.source_id)?;
            size.string(&chat.chat_id)?;
        }
        size.vector(&self.records)?;
        for RecordRef {
            source_id,
            record_id,
        } in &self.records
        {
            size.string(source_id)?;
            size.string(record_id)?;
        }
        writeup(&self.writeup, work, &mut size)?;
        Ok(size.bytes)
    }
}
impl StaleWriteup {
    /// Includes its header; no Context or saved reflection is counted here.
    pub(in super::super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = Size::new(size_of::<Self>(), work)?;
        size.string(&self.saved_at)?;
        writeup(&self.writeup, work, &mut size)?;
        Ok(size.bytes)
    }
}
impl SavedFacts {
    /// Includes this envelope and all embedded Context/stale prose exactly once.
    pub(in super::super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = Size::new(size_of::<Self>(), work)?;
        period(&self.period, &mut size)?;
        nodes(self.nodes.as_ref(), &mut size)?;
        for text in [&self.fingerprint, &self.code, &self.saved_at] {
            size.string(text)?;
        }
        size.optional(self.scores.as_ref())?;
        size.add(heap(
            context_size::retained_bytes(&self.context, work)?,
            size_of::<Context>(),
        )?)?;
        if let Some(value) = &self.stale_writeup {
            size.add(heap(
                value.retained_bytes(work)?,
                size_of::<StaleWriteup>(),
            )?)?;
        }
        Ok(size.bytes)
    }
}
impl SavedScores {
    /// Includes the envelope and Pushback header plus all kept score capacities.
    pub(in super::super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = Size::new(size_of::<Self>(), work)?;
        period(&self.period, &mut size)?;
        nodes(self.nodes.as_ref(), &mut size)?;
        size.string(&self.saved_at)?;
        pushback(&self.pushback, &mut size)?;
        Ok(size.bytes)
    }
}
impl KeptScores {
    /// Includes the returned header, raw-file digest and complete kept scores.
    pub(in super::super) fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = Size::new(size_of::<Self>(), work)?;
        size.string(&self.digest)?;
        pushback(&self.pushback, &mut size)?;
        Ok(size.bytes)
    }
}

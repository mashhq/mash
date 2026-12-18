//! Actual owned heap capacities of a reflection Context, including paid facts.
use super::{Result, Work};
use mash_protocol::insights::reflection::{Context, MessageRef};

pub(super) struct Size<'a, 'b> {
    pub bytes: usize,
    work: &'a Work<'b>,
}
impl<'a, 'b> Size<'a, 'b> {
    pub fn new(bytes: usize, work: &'a Work<'b>) -> Result<Self> {
        work.allocation(bytes)?;
        Ok(Self { bytes, work })
    }
    pub fn add(&mut self, bytes: usize) -> Result<()> {
        self.bytes = self
            .bytes
            .checked_add(bytes)
            .ok_or(super::topics::Error::Budget)?;
        self.work.allocation(self.bytes)?;
        Ok(())
    }
    pub fn string(&mut self, value: &String) -> Result<()> {
        self.add(value.capacity())
    }
    pub fn optional(&mut self, value: Option<&String>) -> Result<()> {
        if let Some(value) = value {
            self.string(value)?;
        }
        Ok(())
    }
    pub fn vector<T>(&mut self, value: &Vec<T>) -> Result<()> {
        self.add(
            value
                .capacity()
                .checked_mul(size_of::<T>())
                .ok_or(super::topics::Error::Budget)?,
        )
    }
    pub fn strings(&mut self, values: &Vec<String>) -> Result<()> {
        self.vector(values)?;
        for value in values {
            self.string(value)?;
        }
        Ok(())
    }
    pub fn reference(&mut self, value: &MessageRef) -> Result<()> {
        self.string(&value.source_id)?;
        self.string(&value.chat_id)?;
        self.string(&value.message_id)
    }
}

/// Includes the Context header. Optional `MemoryFacts`' inline header is in it.
pub(super) fn retained_bytes(value: &Context, work: &Work<'_>) -> Result<usize> {
    let mut size = Size::new(size_of::<Context>(), work)?;
    size.string(&value.period.start)?;
    size.string(&value.period.end)?;
    size.string(&value.period.time_zone)?;
    size.string(&value.source_revision)?;
    size.string(&value.history_fingerprint)?;
    size.vector(&value.coverage.sources)?;
    for source in &value.coverage.sources {
        size.string(&source.id)?;
        size.string(&source.node)?;
        size.string(&source.record_revision)?;
    }
    size.strings(&value.coverage.warnings)?;
    size.strings(&value.read.agents)?;
    size.strings(&value.read.machines)?;
    size.vector(&value.repositories)?;
    for row in &value.repositories {
        size.string(&row.name)?;
    }
    size.vector(&value.agents)?;
    for row in &value.agents {
        size.string(&row.agent)?;
    }
    size.vector(&value.machines)?;
    for row in &value.machines {
        size.string(&row.node)?;
    }
    size.vector(&value.chats)?;
    for row in &value.chats {
        size.string(&row.reference.source_id)?;
        size.string(&row.reference.chat_id)?;
        size.string(&row.title)?;
        size.string(&row.first_prompt)?;
        size.optional(row.repository.as_ref())?;
        size.string(&row.agent)?;
        size.string(&row.machine)?;
        size.optional(row.started_at.as_ref())?;
        size.optional(row.cluster.as_ref())?;
    }
    size.vector(&value.repeated_instructions)?;
    for row in &value.repeated_instructions {
        size.string(&row.text)?;
        size.vector(&row.messages)?;
        for message in &row.messages {
            size.reference(message)?;
        }
    }
    size.vector(&value.similar_instructions)?;
    for row in &value.similar_instructions {
        size.string(&row.text)?;
        size.vector(&row.messages)?;
        for message in &row.messages {
            size.reference(message)?;
        }
    }
    size.vector(&value.repeated_commands)?;
    for row in &value.repeated_commands {
        size.string(&row.command)?;
        size.vector(&row.messages)?;
        for message in &row.messages {
            size.reference(message)?;
        }
    }
    if let Some(friction) = &value.friction {
        size.string(&friction.model)?;
        size.string(&friction.scorer)?;
        size.vector(&friction.sample)?;
        for row in &friction.sample {
            size.reference(&row.reference)?;
            size.string(&row.text)?;
        }
    }
    size.vector(&value.projects)?;
    for row in &value.projects {
        size.string(&row.name)?;
    }
    size.optional(value.late_sessions.top_repository.as_ref())?;
    size.vector(&value.sample)?;
    for row in &value.sample {
        size.reference(&row.reference)?;
        size.string(&row.text)?;
    }
    if let Some(memory) = &value.memory {
        size.add(super::memory::retained_bytes(memory, work)?)?;
    }
    Ok(size.bytes)
}

//! Deterministic candidate inputs and standing decision scores; never inference.
mod bounds;
mod candidates;
mod sample;
mod scores;

use super::{
    Result, Work,
    facts::Core,
    history::{PeriodHistory, Prompt},
};
use mash_protocol::insights::reflection::MessageRef;

pub(super) struct Candidate<'h, 'd> {
    pub prompt: &'h Prompt<'d>,
    pub agent_said: &'h str,
    pub person_wrote: &'h str,
    pub input: String,
}
impl Candidate<'_, '_> {
    pub fn reference(&self) -> MessageRef {
        let row = self.prompt.message.row;
        MessageRef {
            source_id: row.source_id.clone(),
            chat_id: row.chat_id.clone(),
            message_id: row.id.clone(),
        }
    }
}

pub(super) struct Found<'h, 'd> {
    pub items: Vec<Candidate<'h, 'd>>,
    history: &'h PeriodHistory<'d>,
    core: &'h Core<'d>,
}
impl Found<'_, '_> {
    /// Own inline header and heap only; borrowed History/Core are charged separately.
    pub fn retained_bytes(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = super::context_size::Size::new(size_of::<Self>(), work)?;
        size.vector(&self.items)?;
        for item in &self.items {
            size.string(&item.input)?;
        }
        Ok(size.bytes)
    }
    pub(in super::super) fn ancestors(&self, work: &Work<'_>) -> Result<usize> {
        let bytes = self
            .history
            .retained_bytes(work)?
            .checked_add(self.core.retained_bytes)
            .and_then(|n| n.checked_add(size_of::<Core<'_>>()))
            .ok_or(super::topics::Error::Budget)?;
        work.allocation(bytes)?;
        Ok(bytes)
    }
}

pub(super) use bounds::{input_bytes, validate};
pub(super) use candidates::candidates;
pub(super) use scores::{pushback, standing};

#[cfg(test)]
mod tests;

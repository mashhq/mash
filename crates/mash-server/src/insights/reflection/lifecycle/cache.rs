//! Cache hits require canonical period identity, this code and kept-score bytes.
use super::{Prose, nodes_bytes, remaining};
use crate::insights::reflection::{Work, period::Resolved, store};
use mash_protocol::insights::reflection::{Reflection, Via, WriteupState};

/// Fingerprint and code are computed by the service, never copied from a body.
pub(in super::super) struct Cache<'a> {
    pub store: &'a store::Store,
    pub nodes: Option<&'a Vec<String>>,
    pub period: &'a Resolved,
    pub fingerprint: &'a str,
    pub code: &'a str,
}
impl Cache<'_> {
    pub(in super::super) fn read(&self, work: &Work<'_>) -> store::Result<Option<Reflection>> {
        let period_bytes = self
            .period
            .identity
            .iter()
            .map(String::capacity)
            .sum::<usize>()
            .saturating_add(self.period.original.start.capacity())
            .saturating_add(self.period.original.end.capacity())
            .saturating_add(self.period.original.time_zone.capacity())
            .saturating_add(size_of::<Resolved>());
        let held = self
            .store
            .retained_bytes(work)?
            .saturating_add(nodes_bytes(self.nodes, work)?)
            .saturating_add(period_bytes.saturating_mul(2))
            .saturating_add(self.fingerprint.len())
            .saturating_add(self.code.len())
            .saturating_add(size_of::<Reflection>());
        let Some(mut facts) = self.store.facts(
            self.nodes.map(Vec::as_slice),
            self.period,
            &remaining(work, held)?,
        )?
        else {
            return Ok(None);
        };
        if facts.fingerprint != self.fingerprint || facts.code != self.code {
            return Ok(None);
        }
        let held = held.saturating_add(facts.retained_bytes(work)?);
        if facts.scores
            != self.store.scores_digest(
                self.nodes.map(Vec::as_slice),
                self.period,
                &remaining(work, held)?,
            )?
        {
            return Ok(None);
        }
        let saved = self.store.get(
            self.nodes.map(Vec::as_slice),
            self.period,
            &remaining(work, held)?,
        )?;
        // Equivalent instants may have been requested in another ISO spelling.
        facts.context.period = self.period.original.clone();
        let Some(saved) = saved.filter(|saved| saved.writeup.generated_by.via == Via::Mashy) else {
            return Ok(Some(Prose::none().with_context(facts.context)));
        };
        work.allocation(held.saturating_add(saved.retained_bytes(work)?))?;
        let prose = if saved.month_fingerprint.as_deref() == Some(self.fingerprint) {
            Prose {
                writeup: Some(Box::new(saved.writeup)),
                state: WriteupState::Current,
                reason: None,
                saved_at: Some(saved.saved_at),
            }
        } else if let Some(stale) = facts
            .stale_writeup
            .filter(|stale| stale.saved_at == saved.saved_at)
        {
            Prose {
                writeup: Some(Box::new(stale.writeup)),
                state: WriteupState::Stale,
                reason: Some(stale.stale_reason),
                saved_at: Some(saved.saved_at),
            }
        } else {
            return Ok(None);
        };
        Ok(Some(prose.with_context(facts.context)))
    }
}

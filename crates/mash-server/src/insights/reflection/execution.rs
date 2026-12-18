//! One admitted canonical snapshot through counting, judgment and derived saves.
mod prompts;
use super::{
    Work, checks, context_size, facts, friction, history, lifecycle,
    lifecycle::{Result, remaining, scores::Held},
    memory,
    period::Resolved,
    store,
};
use mash_protocol::{
    analytics::Dataset,
    insights::reflection::{InterruptedChat, MemoryRows, Reflection, Writeup},
};

/// Built only after authority, selection and uploaded claim checks. Incoming
/// paid scores have already been durably kept before the canonical read.
pub(super) struct Measured {
    pub dataset: Dataset,
    pub period: Resolved,
    pub nodes: Option<Vec<String>>,
    pub store: Option<store::Store>,
    pub scores: Option<Held>,
    pub settle_incoming: bool,
    pub memory: Option<MemoryRows>,
    pub interruptions: Option<Vec<InterruptedChat>>,
    pub exclude_subagents: bool,
    pub writeup: Option<Box<Writeup>>,
    pub fingerprint: Option<String>,
    pub code: Option<String>,
    pub saved_at: String,
}
impl Measured {
    fn fixed(&self, work: &Work<'_>) -> Result<usize> {
        Ok(size_of::<Self>()
            .saturating_add(lifecycle::nodes_bytes(self.nodes.as_ref(), work)?)
            .saturating_add(
                self.store
                    .as_ref()
                    .map_or(Ok(0), |value| value.retained_bytes(work))?,
            )
            .saturating_add(self.fingerprint.as_ref().map_or(0, String::capacity))
            .saturating_add(self.code.as_ref().map_or(0, String::capacity))
            .saturating_add(self.saved_at.capacity()))
    }
    fn auxiliary(&self, work: &Work<'_>) -> Result<usize> {
        let mut size = context_size::Size::new(self.fixed(work)?, work)?;
        if let Some(rows) = &self.memory {
            size.add(memory::input_bytes(rows, work)?)?;
        }
        if let Some(rows) = &self.interruptions {
            size.vector(rows)?;
            for row in rows {
                size.string(&row.source_id)?;
                size.string(&row.chat_id)?;
            }
        }
        if let Some(value) = &self.writeup {
            size.add(checks::writeup_bytes(value, work)?)?;
        }
        Ok(size.bytes)
    }
    fn held(&self, work: &Work<'_>) -> Result<usize> {
        Ok(self.auxiliary(work)?.saturating_add(
            self.scores
                .as_ref()
                .map_or(Ok(0), |value| value.retained_bytes(work))?,
        ))
    }
    pub(super) fn reflect(mut self, work: &Work<'_>) -> Result<Reflection> {
        let history = history::read(
            &self.dataset,
            &self.period,
            self.exclude_subagents,
            &remaining(work, self.held(work)?)?,
        )?;
        if self.settle_incoming && self.store.is_some() && self.scores.is_some() {
            let core = facts::prepare(&history, &remaining(work, self.held(work)?)?)?;
            let found = friction::candidates(&history, &core, &remaining(work, self.held(work)?)?)?;
            if let (Some(store), Some(held)) = (self.store.as_ref(), self.scores.take()) {
                self.scores = Some(lifecycle::scores::settle_incoming(
                    store,
                    self.nodes.as_ref(),
                    &self.period,
                    held,
                    &found,
                    &self.saved_at,
                    &remaining(work, self.auxiliary(work)?)?,
                )?);
            }
        }
        let input = facts::Inputs {
            interruptions: self.interruptions.as_ref(),
            scores: self.scores.as_ref().map(|value| &value.pushback),
            memory: self.memory.as_ref(),
        };
        // Context assembly admits its actual signal inputs. Reserve the other
        // owned request fields and the kept-score envelope/digest alongside it.
        let mut extra = self.fixed(work)?;
        if let Some(value) = &self.writeup {
            extra = extra.saturating_add(checks::writeup_bytes(value, work)?);
        }
        if let Some(value) = &self.scores {
            extra = extra.saturating_add(
                value
                    .retained_bytes(work)?
                    .saturating_sub(friction::input_bytes(&value.pushback, work)?),
            );
        }
        let context = facts::build(&history, &input, &remaining(work, extra)?)?;
        let incoming = self.writeup.take().map(|value| *value);
        // Judging charges its History, Context, memory, Store and selector
        // inputs. Scores and interruption buffers remain unrelated live data.
        let judge_extra = self
            .held(work)?
            .saturating_sub(self.fixed(work)?)
            .saturating_sub(
                self.memory
                    .as_ref()
                    .map_or(Ok(0), |rows| memory::input_bytes(rows, work))?,
            );
        let prose = lifecycle::Judging {
            store: self.store.as_ref(),
            nodes: self.nodes.as_ref(),
            history: &history,
            facts: &context,
            memory: self.memory.as_ref(),
            fingerprint: self.fingerprint.as_deref(),
            saved_at: &self.saved_at,
        }
        .run(incoming, &remaining(work, judge_extra)?)?;
        let result = prose.with_context(context);
        self.keep_facts(&result, &history, work)?;
        // All canonical rows and signal buffers die here, before the HTTP
        // facade allocates its encoded response beside this owned result.
        Ok(result)
    }
    fn keep_facts(
        &self,
        result: &Reflection,
        history: &history::PeriodHistory<'_>,
        work: &Work<'_>,
    ) -> Result<()> {
        let (Some(store), Some(fingerprint), Some(code)) =
            (&self.store, &self.fingerprint, &self.code)
        else {
            return Ok(());
        };
        let retained = self
            .held(work)?
            .saturating_add(history.retained_bytes(work)?);
        let result_bytes = response_bytes(result, work)?;
        // This is a bounded derived copy: oversize facts are not kept by Store,
        // while the measured response and independently paid scores survive.
        work.allocation(
            retained
                .saturating_add(result_bytes.saturating_mul(2))
                .saturating_add(self.fixed(work)?.saturating_mul(2))
                .saturating_add(1024),
        )?;
        let stale_writeup = match (&result.writeup, result.stale_reason, &result.saved_at) {
            (Some(writeup), Some(reason), Some(saved_at)) => Some(store::StaleWriteup {
                saved_at: saved_at.clone(),
                stale_reason: reason,
                writeup: (**writeup).clone(),
            }),
            _ => None,
        };
        let saved = store::SavedFacts {
            format_version: 2,
            nodes: self.nodes.clone(),
            period: self.period.original.clone(),
            fingerprint: fingerprint.clone(),
            code: code.clone(),
            saved_at: self.saved_at.clone(),
            context: (*result.context).clone(),
            stale_writeup,
            scores: self.scores.as_ref().and_then(|value| value.digest.clone()),
        };
        store.save_facts(
            &saved,
            &remaining(
                work,
                retained
                    .saturating_add(result_bytes)
                    .saturating_add(saved.retained_bytes(work)?),
            )?,
        )?;
        Ok(())
    }
}

pub(super) fn response_bytes(result: &Reflection, work: &Work<'_>) -> Result<usize> {
    let mut size = context_size::Size::new(size_of::<Reflection>(), work)?;
    size.add(context_size::retained_bytes(&result.context, work)?)?;
    if let Some(value) = &result.writeup {
        size.add(checks::writeup_bytes(value, work)?)?;
    }
    size.optional(result.saved_at.as_ref())?;
    Ok(size.bytes)
}

#[cfg(test)]
mod tests;

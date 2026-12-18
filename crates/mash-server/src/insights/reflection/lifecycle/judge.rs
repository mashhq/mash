//! Revalidate saved prose without discarding independent paid prompt scores.
use super::{Error, Prose, Result, nodes_bytes, remaining};
use crate::insights::reflection::{
    Work, checks, context_size, history::PeriodHistory, memory, store,
};
use mash_protocol::insights::reflection::{
    ChatRef, Context, StaleReason, Via, Writeup, WriteupState, memory::MemoryRows,
};

pub(in super::super) struct Judging<'a, 'data> {
    pub store: Option<&'a store::Store>,
    pub nodes: Option<&'a Vec<String>>,
    pub history: &'a PeriodHistory<'data>,
    pub facts: &'a Context,
    pub memory: Option<&'a MemoryRows>,
    /// Only the service's independently measured fingerprint belongs here.
    pub fingerprint: Option<&'a str>,
    pub saved_at: &'a str,
}
impl Judging<'_, '_> {
    fn external(&self, work: &Work<'_>) -> Result<usize> {
        Ok(self
            .store
            .map_or(Ok(0), |store| store.retained_bytes(work))?
            .saturating_add(nodes_bytes(self.nodes, work)?)
            .saturating_add(
                self.memory
                    .map_or(Ok(0), |rows| memory::input_bytes(rows, work))?,
            )
            .saturating_add(self.fingerprint.map_or(0, str::len))
            .saturating_add(self.saved_at.len())
            .saturating_add(size_of::<Prose>()))
    }
    fn held(&self, work: &Work<'_>) -> Result<usize> {
        Ok(self
            .external(work)?
            .saturating_add(self.history.retained_bytes(work)?)
            .saturating_add(context_size::retained_bytes(self.facts, work)?))
    }
    fn record_refs(&self, held: usize, work: &Work<'_>) -> Result<Vec<store::RecordRef>> {
        let Some(rows) = self.memory else {
            return Ok(Vec::new());
        };
        // Names borrows the rows; its own admission already charges them.
        let child = remaining(work, held.saturating_sub(memory::input_bytes(rows, work)?))?;
        let names = memory::names(rows, &child)?;
        let scratch = names.len().saturating_mul(128);
        let mut bytes = 0usize;
        for (source, id) in &names {
            work.check()?;
            bytes = bytes
                .saturating_add(source.len())
                .saturating_add(id.len())
                .saturating_add(size_of::<store::RecordRef>());
        }
        work.allocation(
            held.saturating_add(scratch)
                .saturating_add(bytes.saturating_mul(2)),
        )?;
        let mut records = Vec::new();
        records
            .try_reserve_exact(names.len())
            .map_err(|_| super::topics::Error::Budget)?;
        for (source_id, record_id) in names {
            work.check()?;
            records.push(store::RecordRef {
                source_id: source_id.to_owned(),
                record_id: record_id.to_owned(),
            });
        }
        Ok(records)
    }
    fn memory_fingerprint(&self, held: usize, work: &Work<'_>) -> Result<Option<String>> {
        self.memory
            .map(|rows| {
                let child = remaining(work, held.saturating_sub(memory::input_bytes(rows, work)?))?;
                Ok(memory::fingerprint(rows, &child)?)
            })
            .transpose()
    }
    fn removed(&self, saved: &store::SavedReflection, work: &Work<'_>) -> Result<bool> {
        let memory = self
            .memory
            .map_or(Ok(0), |rows| memory::input_bytes(rows, work))?;
        let other = self
            .external(work)?
            .saturating_sub(memory)
            .saturating_add(context_size::retained_bytes(self.facts, work)?);
        removed(saved, self.history, self.memory, &remaining(work, other)?)
    }
    fn shares(&self, saved: &mut store::SavedReflection, work: &Work<'_>) -> Result<()> {
        let other = self
            .external(work)?
            .saturating_add(saved.retained_bytes(work)?)
            .saturating_sub(checks::writeup_bytes(&saved.writeup, work)?);
        checks::with_shares(
            &mut saved.writeup,
            self.history,
            self.facts,
            &remaining(work, other)?,
        )?;
        Ok(())
    }
    fn save(&self, saved: &store::SavedReflection, work: &Work<'_>) -> Result<()> {
        let held = self.held(work)?.saturating_add(saved.retained_bytes(work)?);
        self.store
            .ok_or(Error::ReportsUnavailable)?
            .save(saved, &remaining(work, held)?)?;
        Ok(())
    }
    fn served(
        &self,
        mut saved: store::SavedReflection,
        stale: bool,
        work: &Work<'_>,
    ) -> Result<Prose> {
        self.shares(&mut saved, work)?;
        Ok(Prose {
            writeup: Some(Box::new(saved.writeup)),
            state: if stale {
                WriteupState::Stale
            } else {
                WriteupState::Current
            },
            reason: stale.then_some(StaleReason::HistoryChanged),
            saved_at: Some(saved.saved_at),
        })
    }
    pub(in super::super) fn run(
        &self,
        incoming: Option<Writeup>,
        work: &Work<'_>,
    ) -> Result<Prose> {
        work.check()?;
        work.allocation(
            self.held(work)?
                .saturating_add(
                    incoming
                        .as_ref()
                        .map_or(Ok(0), |value| checks::writeup_bytes(value, work))?,
                )
                .saturating_add(1024),
        )?;
        let Some(store) = self.store else {
            return if incoming.is_some() {
                Err(Error::ReportsUnavailable)
            } else {
                Ok(Prose::none())
            };
        };
        if let Some(writeup) = incoming {
            return self.new_writeup(writeup, work);
        }
        let Some(mut saved) = store.get(
            self.nodes.map(Vec::as_slice),
            self.history.period,
            &remaining(work, self.held(work)?)?,
        )?
        else {
            return Ok(Prose::none());
        };
        if saved.writeup.generated_by.via != Via::Mashy {
            return Ok(Prose::none());
        }
        if self.removed(&saved, work)? {
            store.delete(
                self.nodes.map(Vec::as_slice),
                self.history.period,
                &remaining(
                    work,
                    self.held(work)?.saturating_add(saved.retained_bytes(work)?),
                )?,
            )?;
            return Ok(Prose::none());
        }
        if saved.history_fingerprint != self.facts.history_fingerprint {
            return self.served(saved, true, work);
        }
        let held = self.held(work)?.saturating_add(saved.retained_bytes(work)?);
        let fingerprint = self.memory_fingerprint(held, work)?;
        if fingerprint.is_some()
            && saved.memory_fingerprint.is_some()
            && fingerprint != saved.memory_fingerprint
        {
            return self.served(saved, true, work);
        }
        let adopt = self.memory.is_some() && saved.memory_fingerprint.is_none();
        if adopt
            || self
                .fingerprint
                .is_some_and(|value| saved.month_fingerprint.as_deref() != Some(value))
        {
            self.shares(&mut saved, work)?;
            if let Some(value) = self.fingerprint {
                work.allocation(
                    self.held(work)?
                        .saturating_add(saved.retained_bytes(work)?)
                        .saturating_add(value.len())
                        .saturating_add(128),
                )?;
                saved.month_fingerprint = Some(value.to_owned());
            }
            if adopt {
                saved.records = self.record_refs(
                    self.held(work)?.saturating_add(saved.retained_bytes(work)?),
                    work,
                )?;
                saved.memory_fingerprint = fingerprint;
            }
            self.save(&saved, work)?;
        }
        self.served(saved, false, work)
    }
    fn new_writeup(&self, mut writeup: Writeup, work: &Work<'_>) -> Result<Prose> {
        if writeup.generated_by.via != Via::Mashy {
            return Err(checks::Error::InvalidWriteup(
                "generated_by: Mash writes reflections itself; another writer's cannot be saved."
                    .to_owned(),
            )
            .into());
        }
        if writeup.format_version != 2 {
            return Err(checks::Error::InvalidWriteup(
                "The reflection writeup format is unsupported.".to_owned(),
            )
            .into());
        }
        let child = remaining(work, self.external(work)?)?;
        checks::validate(&writeup, self.history, self.facts, None, &child)?;
        checks::with_counts_and_shares(&mut writeup, self.history, self.facts, &child)?;
        let held = self
            .held(work)?
            .saturating_add(checks::writeup_bytes(&writeup, work)?);
        let records = self.record_refs(held, work)?;
        let mut records_bytes = records
            .capacity()
            .saturating_mul(size_of::<store::RecordRef>());
        for row in &records {
            work.check()?;
            records_bytes = records_bytes
                .saturating_add(row.source_id.capacity())
                .saturating_add(row.record_id.capacity());
        }
        let memory_fingerprint =
            self.memory_fingerprint(held.saturating_add(records_bytes), work)?;
        let mut chat_bytes = 0usize;
        for (source, chat) in self.history.chats.keys() {
            work.check()?;
            chat_bytes = chat_bytes
                .saturating_add(source.len())
                .saturating_add(chat.len())
                .saturating_add(size_of::<ChatRef>());
        }
        let extra = nodes_bytes(self.nodes, work)?
            .saturating_add(chat_bytes)
            .saturating_add(self.facts.history_fingerprint.capacity())
            .saturating_add(self.facts.source_revision.capacity())
            .saturating_add(self.history.period.original.start.capacity())
            .saturating_add(self.history.period.original.end.capacity())
            .saturating_add(self.history.period.original.time_zone.capacity())
            .saturating_add(self.fingerprint.map_or(0, str::len))
            .saturating_add(self.saved_at.len())
            .saturating_add(1024);
        work.allocation(
            held.saturating_add(records_bytes)
                .saturating_add(extra.saturating_mul(2)),
        )?;
        let mut chats = Vec::new();
        chats
            .try_reserve_exact(self.history.chats.len())
            .map_err(|_| super::topics::Error::Budget)?;
        for (source, chat) in self.history.chats.keys() {
            work.check()?;
            chats.push(ChatRef {
                source_id: (*source).to_owned(),
                chat_id: (*chat).to_owned(),
            });
        }
        let nodes = self
            .nodes
            .map(|nodes| {
                let mut copied = Vec::new();
                copied
                    .try_reserve_exact(nodes.len())
                    .map_err(|_| super::topics::Error::Budget)?;
                for node in nodes {
                    work.check()?;
                    copied.push(node.clone());
                }
                Ok::<_, super::topics::Error>(copied)
            })
            .transpose()?;
        let saved = store::SavedReflection {
            format_version: 2,
            nodes,
            period: self.history.period.original.clone(),
            history_fingerprint: self.facts.history_fingerprint.clone(),
            source_revision: self.facts.source_revision.clone(),
            saved_at: self.saved_at.to_owned(),
            chats,
            writeup,
            month_fingerprint: self.fingerprint.map(str::to_owned),
            records,
            memory_fingerprint,
        };
        self.save(&saved, work)?;
        self.served(saved, false, work)
    }
}

/// Evidence loss alone, shared with monthly adoption before facts exist.
pub(in super::super) fn removed(
    saved: &store::SavedReflection,
    history: &PeriodHistory<'_>,
    rows: Option<&MemoryRows>,
    work: &Work<'_>,
) -> Result<bool> {
    let held = history
        .retained_bytes(work)?
        .saturating_add(saved.retained_bytes(work)?)
        .saturating_add(rows.map_or(Ok(0), |rows| memory::input_bytes(rows, work))?);
    work.allocation(held)?;
    for chat in &saved.chats {
        work.check()?;
        if !history
            .chats
            .contains_key(&(chat.source_id.as_str(), chat.chat_id.as_str()))
        {
            return Ok(true);
        }
    }
    let child = remaining(
        work,
        held.saturating_sub(history.retained_bytes(work)?)
            .saturating_sub(checks::writeup_bytes(&saved.writeup, work)?),
    )?;
    if !checks::still_cited(&saved.writeup, history, &child)? {
        return Ok(true);
    }
    if let Some(rows) = rows {
        let child = remaining(work, held.saturating_sub(memory::input_bytes(rows, work)?))?;
        let names = memory::names(rows, &child)?;
        for record in &saved.records {
            work.check()?;
            if !names.contains(&(record.source_id.as_str(), record.record_id.as_str())) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

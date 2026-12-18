//! Evidence loss removes prose; growth and revisions make it stale.
use super::{StorageError as Error, StorageResult as Result, Store, Work, store};
use crate::insights::reflection::{self, checks, history::PeriodHistory, memory, period, sections};
use mash_model::platform;
use mash_protocol::insights::{
    document_sections::{
        Draft, Provenance, RecordRef, ReportSectionKind as Kind, Saved, SectionResult, State,
    },
    reflection::{ChatRef, Context, memory::MemoryRows},
};

pub(in super::super) struct Sources<'a, 'b> {
    pub history: &'a PeriodHistory<'b>,
    pub memory: Option<&'a MemoryRows>,
}

impl Sources<'_, '_> {
    fn bounded<'a>(&self, work: &'a Work<'a>) -> Result<Work<'a>> {
        let history = self.history.retained_bytes(work)?;
        let memory = self
            .memory
            .map(|rows| memory::input_bytes(rows, work))
            .transpose()?
            .unwrap_or(0);
        Ok(Work {
            deadline: work.deadline,
            cancelled: work.cancelled,
            max_bytes: work
                .max_bytes
                .checked_sub(history.saturating_add(memory))
                .ok_or(reflection::topics::Error::Budget)?,
        })
    }
}

fn identity(
    saved: &Saved,
    scope_key: &str,
    kind: Kind,
    sources: &Sources<'_, '_>,
    work: &Work<'_>,
) -> Result<()> {
    if saved.scope_key != scope_key
        || saved.content.kind() != kind
        || period::resolve(&saved.provenance.period, work)?.identity
            != sources.history.period.identity
    {
        return Err(Error::Invalid("The section identity does not match."));
    }
    Ok(())
}

impl Store {
    pub(in super::super) fn save(
        &self,
        scope_key: &str,
        sources: &Sources<'_, '_>,
        payload: (Draft, Provenance),
        facts: &Context,
        work: &Work<'_>,
    ) -> Result<Saved> {
        let bounded = sources.bounded(work)?;
        let work = &bounded;
        let (draft, provenance) = payload;
        let provenance_bytes = super::bounds::provenance(&provenance, work)?;
        let checking = Work {
            deadline: work.deadline,
            cancelled: work.cancelled,
            max_bytes: work
                .max_bytes
                .checked_sub(provenance_bytes)
                .ok_or(reflection::topics::Error::Budget)?,
        };
        let content =
            sections::checked(draft, provenance.clone(), sources.history, facts, &checking)?;
        let mut chats = Vec::new();
        chats
            .try_reserve_exact(sources.history.chats.len())
            .map_err(|_| reflection::topics::Error::Budget)?;
        for &(source_id, chat_id) in sources.history.chats.keys() {
            work.check()?;
            chats.push(ChatRef {
                source_id: source_id.into(),
                chat_id: chat_id.into(),
            });
        }
        let mut records = Vec::new();
        if let Some(rows) = sources.memory {
            for (source_id, record_id) in memory::names(rows, work)? {
                work.check()?;
                records
                    .try_reserve_exact(1)
                    .map_err(|_| reflection::topics::Error::Budget)?;
                records.push(RecordRef {
                    source_id: source_id.into(),
                    record_id: record_id.into(),
                });
            }
        }
        let saved = Saved {
            format_version: 1,
            scope_key: scope_key.into(),
            provenance,
            content,
            history_fingerprint: sources.history.fingerprint(work)?,
            chats,
            records,
            memory_fingerprint: sources
                .memory
                .map(|rows| memory::fingerprint(rows, work))
                .transpose()?,
        };
        let path = self.path(scope_key, saved.content.kind(), work)?;
        let _lock = store::lock(&self.directory, work)?;
        self.write(&path, saved, work)
    }

    pub(in super::super) fn get(
        &self,
        scope_key: &str,
        kind: Kind,
        sources: &Sources<'_, '_>,
        work: &Work<'_>,
    ) -> Result<Option<SectionResult>> {
        let bounded = sources.bounded(work)?;
        let work = &bounded;
        let path = self.path(scope_key, kind, work)?;
        let _lock = store::lock(&self.directory, work)?;
        let Some(mut saved) = self.read(&path, work)? else {
            return Ok(None);
        };
        identity(&saved, scope_key, kind, sources, work)?;
        let mut lost = false;
        for chat in &saved.chats {
            work.check()?;
            lost |= !sources
                .history
                .chats
                .contains_key(&(chat.source_id.as_str(), chat.chat_id.as_str()));
        }
        if let Some(rows) = sources.memory {
            let names = memory::names(rows, work)?;
            for record in &saved.records {
                work.check()?;
                lost |= !names.contains(&(record.source_id.as_str(), record.record_id.as_str()));
            }
        }
        // Move prose through the original citation checker; don't clone all text.
        let writeup = sections::as_writeup(saved.content, saved.provenance.clone());
        lost |= !checks::still_cited(&writeup, sources.history, work)?;
        if lost {
            platform::durable::remove_file(&path)?;
            return Ok(None);
        }
        saved.content = sections::split(writeup)
            .into_iter()
            .find(|draft| draft.kind() == kind)
            .ok_or(Error::Invalid("The section kind is unsupported."))?;
        let current_memory = sources
            .memory
            .map(|rows| memory::fingerprint(rows, work))
            .transpose()?;
        let current = saved.history_fingerprint == sources.history.fingerprint(work)?
            && saved.provenance.source_revision == sources.history.dataset.source_revision
            && saved.memory_fingerprint == current_memory;
        Ok(Some(SectionResult {
            state: if current {
                State::Current
            } else {
                State::Stale
            },
            saved,
        }))
    }
}

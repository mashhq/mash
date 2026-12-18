//! Move paid text idempotently; the caller retains the old lock and file.
use super::{StorageError as Error, StorageResult as Result, Store, Work, store};
use crate::insights::reflection::{period, sections};
use mash_protocol::insights::{
    document_sections::{Provenance, RecordRef, Saved},
    reflection::Via,
};

impl Store {
    /// Retire the legacy file only after this returns successfully. Existing
    /// matching sections survive; corruption is never overwritten by adoption.
    pub(in super::super) fn adopt(
        &self,
        scope_key: &str,
        saved: store::SavedReflection,
        work: &Work<'_>,
    ) -> Result<()> {
        work.check()?;
        if saved.writeup.generated_by.via != Via::Mashy {
            return Err(Error::Invalid("Only Mashy's text can be moved."));
        }
        let retained = saved.retained_bytes(work)?;
        let bounded = Work {
            deadline: work.deadline,
            cancelled: work.cancelled,
            max_bytes: work
                .max_bytes
                .checked_sub(retained)
                .ok_or(crate::insights::analysis::topics::Error::Budget)?,
        };
        let work = &bounded;
        let period = period::resolve(&saved.period, work)?;
        let provenance = Provenance {
            period: saved.period,
            source_revision: saved.source_revision,
            generated_by: saved.writeup.generated_by.clone(),
            generated_at: saved.writeup.generated_at.clone(),
        };
        let _lock = store::lock(&self.directory, work)?;
        for content in sections::split(saved.writeup) {
            work.check()?;
            let path = self.path(scope_key, content.kind(), work)?;
            if let Some(held) = self.read(&path, work)? {
                if held.scope_key != scope_key
                    || held.content.kind() != content.kind()
                    || period::resolve(&held.provenance.period, work)?.identity != period.identity
                {
                    return Err(Error::Invalid("The section identity does not match."));
                }
                continue;
            }
            let mut records = Vec::new();
            records
                .try_reserve_exact(saved.records.len())
                .map_err(|_| crate::insights::analysis::topics::Error::Budget)?;
            for record in &saved.records {
                work.check()?;
                records.push(RecordRef {
                    source_id: record.source_id.clone(),
                    record_id: record.record_id.clone(),
                });
            }
            let section = Saved {
                format_version: 1,
                scope_key: scope_key.into(),
                provenance: provenance.clone(),
                content,
                history_fingerprint: saved.history_fingerprint.clone(),
                chats: saved.chats.clone(),
                records,
                memory_fingerprint: saved.memory_fingerprint.clone(),
            };
            self.write(&path, section, work)?;
        }
        Ok(())
    }
}

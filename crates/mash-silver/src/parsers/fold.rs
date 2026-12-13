//! One pass over a JSONL history, record by record, that can stop after any
//! complete record and resume there from a snapshot (GitHub #351).
//!
//! The snapshot holds everything the pass has gathered: the messages so far
//! and every piece of state the next record or the end of the file reads.
//! Resuming it and reading the records after it gives what reading the whole
//! file gives; `fold_tests.rs` checks that at every record boundary.
use super::super::json::Kind;
use super::super::{Chat, NormalizedMessage, ParsedFile, start};
use super::{ExtractedMessage, RejectedRecords, claude, codex};
use crate::AppError;
use crate::provider::Provider;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub(crate) struct Fold<'a> {
    path: &'a Path,
    provider: Provider,
    rejected: RejectedRecords,
    messages: super::super::messages::Builder,
    session_id: Option<String>,
    project: Option<String>,
    repository: Option<String>,
    claude: claude::Identity,
    codex: codex::Extractor,
    codex_subagent: Option<crate::subagent::Subagent>,
    start: start::Observer,
    named: Option<String>,
    /// The result an unprovable ancestry decided before the end.
    ended: Option<Result<ParsedFile, AppError>>,
    /// Records read, counting blank ones, for diagnostics' line numbers.
    pub(super) lines: usize,
}

/// A pass stopped after a complete record.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    provider: Provider,
    lines: usize,
    rejected: Rejected,
    session_id: Option<String>,
    project: Option<String>,
    repository: Option<String>,
    claude: claude::State,
    codex: codex::Extractor,
    codex_subagent: Option<crate::subagent::Subagent>,
    start: start::Observer,
    named: Option<String>,
    messages: Vec<NormalizedMessage>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rejected {
    count: u64,
    first: Option<crate::diagnostics::RecordIssue>,
    readable_after: bool,
}

impl<'a> Fold<'a> {
    pub(crate) fn new(path: &'a Path, provider: Provider) -> Self {
        Self {
            path,
            provider,
            rejected: RejectedRecords::default(),
            messages: super::super::messages::Builder::default(),
            session_id: None,
            project: None,
            repository: None,
            claude: claude::Identity::default(),
            codex: codex::Extractor::default(),
            codex_subagent: None,
            start: start::Observer::default(),
            named: None,
            ended: None,
            lines: 0,
        }
    }

    /// Resume a pass that stopped at `snapshot` over the same file.
    pub(crate) fn resume(path: &'a Path, snapshot: Snapshot) -> Result<Self, AppError> {
        let mut messages = super::super::messages::Builder::default();
        for message in snapshot.messages {
            messages.push(message)?;
        }
        Ok(Self {
            path,
            provider: snapshot.provider,
            rejected: RejectedRecords {
                count: snapshot.rejected.count,
                first: snapshot.rejected.first,
                readable_after: snapshot.rejected.readable_after,
            },
            messages,
            session_id: snapshot.session_id,
            project: snapshot.project,
            repository: snapshot.repository,
            claude: claude::Identity::restore(snapshot.claude)?,
            codex: snapshot.codex,
            codex_subagent: snapshot.codex_subagent,
            start: snapshot.start,
            named: snapshot.named,
            ended: None,
            lines: snapshot.lines,
        })
    }

    /// The pass so far, or `None` once its result is decided.
    pub(crate) fn snapshot(&mut self) -> Result<Option<Snapshot>, AppError> {
        if self.ended.is_some() {
            return Ok(None);
        }
        let mut messages = Vec::with_capacity(self.messages.len());
        for index in 0..self.messages.len() {
            messages.push(
                self.messages
                    .get(index)?
                    .ok_or_else(|| AppError::internal("parsed message is missing"))?
                    .into_owned(),
            );
        }
        Ok(Some(Snapshot {
            provider: self.provider,
            lines: self.lines,
            rejected: Rejected {
                count: self.rejected.count,
                first: self.rejected.first.clone(),
                readable_after: self.rejected.readable_after,
            },
            session_id: self.session_id.clone(),
            project: self.project.clone(),
            repository: self.repository.clone(),
            claude: self.claude.state()?,
            codex: self.codex.clone(),
            codex_subagent: self.codex_subagent.clone(),
            start: self.start.clone(),
            named: self.named.clone(),
            messages,
        }))
    }

    /// Read the records of `file`, which follows what was read so far.
    pub(crate) fn read(&mut self, file: std::fs::File) -> Result<(), AppError> {
        let reader = std::io::BufReader::new(file);
        if self.provider == Provider::Codex {
            let mut lines = super::super::records::codex::Lines::starting_at(reader, self.lines);
            while let Some(line) = lines.next() {
                let line = line?;
                self.line(lines.physical_line(), &line)?;
            }
            self.lines = lines.physical_line();
        } else {
            let base = self.lines;
            for (index, line) in super::super::records::Lines::new(reader).enumerate() {
                self.line(base + index + 1, &line?)?;
            }
        }
        Ok(())
    }

    /// Read the record on line `number`.
    pub(super) fn line(&mut self, number: usize, line: &str) -> Result<(), AppError> {
        self.lines = number;
        if self.ended.is_some() || line.trim().is_empty() {
            return Ok(());
        }
        match self.record(line) {
            Ok(()) => Ok(()),
            Err(Stop::Unprovable(error)) => {
                let rejected = std::mem::take(&mut self.rejected);
                self.ended = Some(rejected.unprovable(error));
                Ok(())
            }
            Err(Stop::Fatal(error)) => Err(error),
        }
    }

    fn record(&mut self, line: &str) -> Result<(), Stop> {
        let (path, provider) = (self.path, self.provider);
        let Some(raw) = self.rejected.decode(path, provider, self.lines, line) else {
            // An unreadable record interrupts a Claude replay: a replay that
            // spans it cannot be proven and later raises conflicting ancestry.
            self.claude.interrupt();
            self.rejected.readable_after = false;
            return Ok(());
        };
        // A readable record after a corrupt one shows the file moved past it:
        // the damage is permanent, not a write still in progress.
        self.rejected.readable_after = self.rejected.count != 0;
        super::capture_metadata(&raw, &mut self.project, &mut self.repository);
        self.start.observe(provider, &raw);
        // The agent renames a session as it goes; the latest name stands.
        if provider == Provider::ClaudeCode
            && let Some(title) = raw.custom_title.as_deref().and_then(crate::dialogue::title)
        {
            self.named = Some(title);
        }
        if provider == Provider::ClaudeCode {
            self.claude.observe(&raw).map_err(Stop::Unprovable)?;
        }
        if provider == Provider::Codex && self.session_id.is_none() && raw.kind == Kind::SessionMeta
        {
            self.session_id = raw
                .payload
                .as_ref()
                .and_then(|payload| payload.id.as_ref().or(payload.session_id.as_ref()))
                .cloned();
            // Only the rollout's own first session_meta describes it; a
            // subagent's rollout goes on to copy its parent's.
            self.start.codex(
                raw.payload
                    .as_ref()
                    .and_then(|payload| payload.source.as_ref()),
            );
            self.codex_subagent = raw
                .payload
                .as_ref()
                .zip(self.session_id.as_deref())
                .and_then(|(payload, own)| codex::subagent(payload, own));
        }
        let extracted = match provider {
            Provider::Codex => self.codex.next(&raw),
            _ => super::claude_message(&raw),
        };
        let Some(mut extracted) = extracted else {
            return Ok(());
        };
        if extracted.content.trim().is_empty() {
            return Ok(());
        }
        super::clean_projection(&mut extracted);
        let subagent = match provider {
            Provider::ClaudeCode => raw.in_subagent(),
            _ => self.codex_subagent.is_some(),
        };
        if subagent && !raw.says_person() {
            super::attribute_to_parent(&mut extracted);
        }
        self.push(extracted)
    }

    fn push(&mut self, mut extracted: ExtractedMessage) -> Result<(), Stop> {
        if self.provider == Provider::ClaudeCode {
            self.claude
                .capture_session(extracted.session_id.take())
                .map_err(Stop::Unprovable)?;
        } else if self.session_id.is_none() {
            self.session_id = extracted.session_id.take();
        }
        let ordinal = i64::try_from(self.messages.len())
            .map_err(|_| Stop::Fatal(AppError::internal("chat contains too many messages")))?;
        if self.provider == Provider::ClaudeCode {
            self.claude
                .push_key(extracted.source_id.clone())
                .map_err(Stop::Unprovable)?;
        }
        let message_key = extracted
            .source_id
            .take()
            .unwrap_or_else(|| ordinal.to_string());
        let id = super::stable_id(
            "message",
            &[
                self.provider.as_str(),
                &self.path.to_string_lossy(),
                &message_key,
            ],
        );
        self.messages
            .push(extracted.normalized(id, ordinal))
            .map_err(Stop::Fatal)?;
        Ok(())
    }

    pub(crate) fn finish(self) -> Result<ParsedFile, AppError> {
        if let Some(ended) = self.ended {
            return ended;
        }
        let Self {
            path,
            provider,
            rejected,
            messages,
            session_id,
            project,
            repository,
            claude,
            codex_subagent,
            start,
            named,
            ..
        } = self;
        // A corrupt final record may be a write in progress: keep the previous
        // contribution until a clean read. Interior damage never heals, so the
        // readable records are applied and the skipped ones still reported.
        if (rejected.count != 0 && !rejected.readable_after) || messages.len() == 0 {
            return Ok(ParsedFile {
                chat: None,
                malformed_records: rejected.count,
                first_record_issue: rejected.first,
            });
        }
        let id = session_id.unwrap_or_else(|| {
            super::stable_id("session", &[provider.as_str(), &path.to_string_lossy()])
        });
        let id = claude.thread_id(&id);
        let ssh_copy = provider == Provider::ClaudeCode
            && claude
                .session()
                .is_some_and(|session| crate::mirror::is_ssh_copy(path, session));
        let subagent = match provider {
            Provider::ClaudeCode => claude
                .sidechain()
                .map(|(session, agent)| crate::subagent::claude(path, session, agent)),
            _ => codex_subagent,
        };
        let mut messages = messages.finish()?;
        if messages.is_empty() {
            return Err(AppError::internal("parser lost normalized messages"));
        }
        let claude_lineage = if provider == Provider::ClaudeCode {
            let (normalized, lineage) = match claude.normalize(&id, messages) {
                Ok(normalized) => normalized,
                Err(error) => return rejected.unprovable(error),
            };
            messages = normalized;
            Some(lineage)
        } else {
            None
        };
        let summary = messages.summary()?;
        Ok(ParsedFile {
            chat: Some(Chat {
                id,
                provider,
                claude_lineage,
                origin: crate::subagent::Origin {
                    started: start.finish(provider, subagent.is_some()),
                    subagent,
                    ssh_copy,
                },
                title_origin: None,
                timestamp_origins: None,
                source: super::super::SourceIdentity::file(path),
                repository: repository
                    .or_else(|| project.as_deref().and_then(super::repository_origin)),
                project,
                // A session's own name says what it was about; its first message
                // is the fallback for sessions that were never named.
                title: named.or(summary.title),
                created_at: summary.created_at,
                updated_at: summary.updated_at,
                messages,
            }),
            malformed_records: rejected.count,
            first_record_issue: rejected.first,
        })
    }
}

/// Why a record ends the pass: ancestry it cannot prove, which keeps the
/// previous contribution when records were skipped, or a failure.
enum Stop {
    Unprovable(AppError),
    Fatal(AppError),
}

//! Own selection claims beside bounded canonical work, then release them before measuring.
use super::super::{
    Work, footprint, history,
    sections::{lookup, service},
    selection::Reading,
};
use super::input::{Input, Operation};
use crate::insights::{
    analysis,
    dispatch::{self, Code},
    source,
};
use mash_protocol::{
    analytics::{Dataset, SourceQuery, Text},
    insights::{
        document_sections::{LookupResult, Page, SectionResult},
        reflection::{InterruptedChat, MemoryRows},
    },
};
use std::path::PathBuf;

pub(super) struct State {
    pub input: Input,
    pub reading: Option<Reading>,
    pub first: Option<SourceQuery>,
    pub projected: Option<SourceQuery>,
    directory: Option<PathBuf>,
}
type Result<T> = std::result::Result<T, Vec<u8>>;

pub(super) fn work_error(error: analysis::topics::Error) -> Vec<u8> {
    analysis::work_failure(error, Code::Deadline)
}
fn history_error(error: &super::super::Error) -> Vec<u8> {
    match error {
        super::super::Error::Work(error) => work_error(*error),
        _ => dispatch::failure(Code::InvalidDataset, "Canonical report history is invalid."),
    }
}

impl State {
    pub fn needs_interruptions(&self) -> bool {
        match &self.input.operation {
            Operation::Read => true,
            Operation::Section(section) => section.draft.is_some(),
            Operation::Lookup(_) => false,
        }
    }
    pub fn open(mut input: Input, directory: Option<PathBuf>, work: &Work<'_>) -> Result<Self> {
        let held = input.retained_bytes(work)?;
        work.allocation(
            held.saturating_mul(6)
                .saturating_add(directory.as_ref().map_or(0, PathBuf::capacity))
                .saturating_add(64 * 1024 * 1024),
        )
        .map_err(work_error)?;
        let scope = service::scope(&input.definition, work).map_err(|error| failure(&error))?;
        let reading = if matches!(input.operation, Operation::Lookup(_)) {
            None
        } else {
            Some(
                Reading::selected(&input.period, Some(&scope), held, work)
                    .map_err(|error| history_error(&error))?,
            )
        };
        let definition_scope = &input.definition.scope;
        let mut first = if let Some(claim) = &input.claim {
            claim.query()
        } else {
            let scope = definition_scope
                .query_scope(&input.period.original)
                .map_err(|_| dispatch::invalid_request())?;
            let mut selection = scope.selection();
            selection.text = Some(Text::Dialogue);
            SourceQuery {
                nodes: None,
                selection: Some(selection),
            }
        };
        first.nodes.clone_from(&definition_scope.nodes);
        let projected = input
            .claim
            .as_ref()
            .and_then(|claim| claim.projected(Text::Dialogue))
            .map(|mut query| {
                query.nodes.clone_from(&input.definition.scope.nodes);
                query
            });
        Ok(Self {
            input,
            reading,
            first: Some(first),
            projected,
            directory,
        })
    }
    pub fn matches(&mut self, data: &mut Dataset, work: &Work<'_>) -> Result<bool> {
        let held = self
            .input
            .retained_bytes(work)?
            .saturating_mul(6)
            .saturating_add(self.directory.as_ref().map_or(0, PathBuf::capacity))
            .saturating_add(64 * 1024 * 1024);
        let child = Work {
            max_bytes: work
                .max_bytes
                .checked_sub(held)
                .ok_or_else(|| work_error(analysis::topics::Error::Budget))?,
            ..*work
        };
        // Canonical data stays alive during independently bounded signal reads.
        // Admit its actual capacities and history workspace before starting them.
        footprint::admit(data, &self.input.period, &child)
            .map_err(|error| history_error(&error))?;
        let Some(claim) = &self.input.claim else {
            return Ok(true);
        };
        claim.matches(data, &child).map_err(|error| match error {
            source::Failure::Work(error) => work_error(error),
            source::Failure::Changed => dispatch::failure(
                Code::SourceChanged,
                "History changed before this report was read. Reload it for current results.",
            ),
        })
    }
    pub fn finish(
        mut self,
        data: Dataset,
        memory: Option<MemoryRows>,
        interruptions: Option<Vec<InterruptedChat>>,
        work: &Work<'_>,
    ) -> Result<Vec<u8>> {
        let held = self
            .input
            .retained_bytes(work)?
            .saturating_add(self.directory.as_ref().map_or(0, PathBuf::capacity));
        let child = Work {
            max_bytes: work
                .max_bytes
                .checked_sub(held)
                .ok_or_else(|| work_error(analysis::topics::Error::Budget))?,
            ..*work
        };
        let Self {
            input,
            directory,
            reading,
            first,
            projected,
        } = self;
        let Input {
            definition,
            period,
            claim,
            operation,
        } = input;
        drop((reading, first, projected, claim));
        let result = {
            let history = history::read(&data, &period, definition.scope.exclude_subagents, &child)
                .map_err(|error| history_error(&error))?;
            if let Operation::Lookup(request) = operation {
                Output::Lookup(
                    lookup::execute(&history, request, &child)
                        .map_err(|error| lookup_failure(&error))?,
                )
            } else {
                let directory = directory.as_ref().ok_or_else(|| {
                    dispatch::failure(
                        Code::ReportsUnavailable,
                        "Saved report storage is not configured.",
                    )
                })?;
                let input = service::Inputs {
                    definition,
                    history: &history,
                    memory: memory.as_ref(),
                    interruptions: interruptions.as_ref(),
                    root: directory,
                };
                match operation {
                    Operation::Read => Output::Read(Box::new(
                        service::read(input, work).map_err(|error| failure(&error))?,
                    )),
                    Operation::Section(section) => Output::Section(Box::new(
                        service::section(input, *section, jiff::Timestamp::now().to_string(), work)
                            .map_err(|error| failure(&error))?,
                    )),
                    Operation::Lookup(_) => return Err(dispatch::invalid_request()),
                }
            }
        };
        drop((data, period, memory, interruptions, directory));
        result.encode(work)
    }
}

enum Output {
    Read(Box<Page>),
    Section(Box<Option<SectionResult>>),
    Lookup(LookupResult),
}
#[derive(serde::Serialize)]
struct Success<'a, T> {
    ok: bool,
    result: &'a T,
}
impl Output {
    fn encode(mut self, work: &Work<'_>) -> Result<Vec<u8>> {
        let held = match &mut self {
            Self::Read(page) => service::page_bytes(page, work).map_err(|error| failure(&error))?,
            Self::Section(section) => {
                service::result_bytes(section, work).map_err(|error| failure(&error))?
            }
            Self::Lookup(result) => {
                lookup::response_bytes(result, work).map_err(|error| lookup_failure(&error))?
            }
        };
        let child = Work {
            max_bytes: work
                .max_bytes
                .checked_sub(held)
                .ok_or_else(|| work_error(analysis::topics::Error::Budget))?,
            ..*work
        };
        let limit = mash_protocol::shared::client::analytics::RUNTIME_RESPONSE_BYTES;
        match &self {
            Self::Read(result) => analysis::output::bounded(
                &Success { ok: true, result },
                limit,
                &child,
                Code::Deadline,
            ),
            Self::Section(result) => analysis::output::bounded(
                &Success { ok: true, result },
                limit,
                &child,
                Code::Deadline,
            ),
            Self::Lookup(result) => analysis::output::bounded(
                &Success { ok: true, result },
                limit,
                &child,
                Code::Deadline,
            ),
        }
    }
}

pub(super) fn lookup_failure(error: &lookup::Error) -> Vec<u8> {
    match error {
        lookup::Error::History(error) => history_error(error),
        lookup::Error::InvalidRequest => dispatch::invalid_request(),
        lookup::Error::EvidenceChanged => dispatch::failure(
            Code::ReportEvidenceChanged,
            "The report's evidence changed. Reload before generating again.",
        ),
    }
}

pub(super) fn failure(error: &service::Error) -> Vec<u8> {
    use super::super::{checks, sections::storage, store};
    match error {
        service::Error::History(super::super::Error::Work(error))
        | service::Error::Store(store::Error::Work(error))
        | service::Error::Section(
            storage::StorageError::Work(error)
            | storage::StorageError::Check(checks::Error::History(super::super::Error::Work(error))),
        ) => work_error(*error),
        service::Error::Document(error) => {
            crate::insights::reports::runtime::document_input_error(error)
        }
        service::Error::Lifecycle(error) => super::super::service::failure(error),
        service::Error::Section(storage::StorageError::Check(checks::Error::InvalidWriteup(
            message,
        ))) => dispatch::failure(Code::InvalidWriteup, message),
        service::Error::HistoryChanged => dispatch::failure(
            Code::ReportHistoryChanged,
            "The report's evidence changed while this section was written. Reload it before generating again.",
        ),
        service::Error::Section(storage::StorageError::Limit(message))
        | service::Error::Store(store::Error::ReflectionLimit(message)) => {
            dispatch::failure(Code::ReportLimit, message)
        }
        service::Error::Section(storage::StorageError::LockTimeout)
        | service::Error::Store(store::Error::LockTimeout) => {
            dispatch::failure(Code::ReportsBusy, "Saved report storage is busy.")
        }
        service::Error::InvalidRequest => dispatch::invalid_request(),
        _ => dispatch::failure(
            Code::InvalidReport,
            "Saved report storage is unavailable or invalid.",
        ),
    }
}

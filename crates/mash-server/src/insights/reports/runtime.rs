//! Native definition operations retain HTTP admission through durable file work.
use super::{Error, documents, service};
use crate::{
    ApiError, App, Identity,
    insights::{analysis, budget, dispatch},
    usage::Asking,
    window::Client,
};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};
use tokio::sync::OwnedSemaphorePermit;
mod questions;
pub(in crate::insights) use questions::decode as decode_questions;

pub(in crate::insights) enum Request {
    Document(Box<documents::service::Request>),
    Questions(mash_protocol::insights::questions::Action),
    Report(Box<service::Request>),
}

pub(in crate::insights) struct Context<'a> {
    pub app: &'a App,
    pub identity: &'a Identity,
    pub client: Option<&'a Client>,
    pub asking: Asking,
    pub reports: Option<&'a Path>,
    pub deadline: Instant,
    pub cancelled: Arc<AtomicBool>,
}

enum Next {
    Complete(Vec<u8>),
    Analysis(Box<service::AnalysisRefresh>),
}

pub(in crate::insights) fn document_input_error(error: &documents::Error) -> Vec<u8> {
    match error {
        documents::Error::Store(Error::Work(error))
        | documents::Error::Period(crate::insights::reflection::Error::Work(error)) => {
            analysis::work_failure(*error, dispatch::Code::Deadline)
        }
        _ => dispatch::invalid_request(),
    }
}

pub(in crate::insights) fn error(error: &Error) -> Vec<u8> {
    use dispatch::Code;
    let (code, message): (Code, &str) = match error {
        Error::Work(error) => return analysis::work_failure(*error, Code::Deadline),
        Error::InvalidId => (Code::InvalidReportId, "Invalid report identifier."),
        Error::InvalidReport(message) => (Code::InvalidReport, message),
        Error::InvalidDefinition(message) => (Code::InvalidReportDefinition, message),
        Error::Limit(message) => (Code::ReportLimit, message),
        Error::Revision => (
            Code::InvalidRequest,
            "Updating a report requires its id and revision.",
        ),
        Error::Conflict => (
            Code::ReportConflict,
            "This report changed. Reload it before editing.",
        ),
        Error::NotFound => (Code::ReportNotFound, "This report no longer exists."),
        Error::LockTimeout => (Code::ReportsBusy, "Saved report storage is busy."),
        Error::Io(cause) => {
            tracing::warn!(kind = ?cause.kind(), "Saved report storage operation failed");
            (
                Code::ReportsUnavailable,
                "Saved report storage could not be accessed.",
            )
        }
    };
    dispatch::failure(code, message)
}

fn document_error(error: &documents::Error) -> Vec<u8> {
    match error {
        documents::Error::Store(cause) => self::error(cause),
        documents::Error::Period(crate::insights::reflection::Error::Work(cause)) => {
            analysis::work_failure(*cause, dispatch::Code::Deadline)
        }
        documents::Error::Period(_) => dispatch::failure(
            dispatch::Code::InvalidReportDefinition,
            "The report period could not be resolved.",
        ),
        documents::Error::UpgradeRequired => dispatch::failure(
            dispatch::Code::UpgradeRequired,
            "This report uses all-history questions. Update Mash on this computer to read or edit it; its saved definition has not changed.",
        ),
    }
}

pub(in crate::insights) fn report_input_error(error: &service::Error) -> Vec<u8> {
    match error {
        service::Error::Store(Error::Work(cause)) => {
            analysis::work_failure(*cause, dispatch::Code::Deadline)
        }
        service::Error::Calendar(cause) => document_input_error(cause),
        _ => dispatch::invalid_request(),
    }
}

fn report_error(error: &service::Error) -> Vec<u8> {
    use dispatch::Code;
    let (code, message) = match error {
        service::Error::Store(cause) => return self::error(cause),
        service::Error::Calendar(cause) => return document_error(cause),
        service::Error::InvalidRequest => return dispatch::invalid_request(),
        service::Error::QueryRequired => (
            Code::QueryRequired,
            "Refreshing a report requires its service query result.",
        ),
        service::Error::DatasetRequired => (
            Code::DatasetRequired,
            "Refreshing an analysis requires current history.",
        ),
        service::Error::ReportConflict => (
            Code::ReportConflict,
            "The resolved query or analysis differs from its saved definition.",
        ),
        service::Error::ResultMismatch => (
            Code::ResultMismatch,
            "The service result does not match the resolved query.",
        ),
        service::Error::InvalidChart => (
            Code::InvalidChart,
            "The chart does not match the report's rows.",
        ),
        service::Error::ResultTooLarge => (
            Code::ResultTooLarge,
            "The report result exceeds its byte limit.",
        ),
        service::Error::Retired => (
            Code::InvalidOptions,
            "NMF, LDA and ad-hoc catalog fitting have retired. Read the stored hierarchy through /v1/analytics/topics; existing saved results remain readable.",
        ),
        service::Error::UnknownSelection => (
            Code::UnknownSelection,
            "An analytical selection is unavailable.",
        ),
    };
    dispatch::failure(code, message)
}

impl Context<'_> {
    pub(in crate::insights) async fn run(
        self,
        input: Request,
        permit: OwnedSemaphorePermit,
    ) -> Result<Vec<u8>, ApiError> {
        let Some(reports) = self.reports else {
            return Ok(dispatch::failure(
                dispatch::Code::ReportsUnavailable,
                "Saved report storage is not configured.",
            ));
        };
        let directory = reports.join(
            blake3::hash(self.identity.group_id.as_bytes())
                .to_hex()
                .as_str(),
        );
        let deadline = self.deadline;
        let cancelled = self.cancelled.clone();
        let result = dispatch::task(
            permit,
            deadline.saturating_duration_since(Instant::now()),
            move || {
                let work = analysis::topics::Work {
                    deadline,
                    cancelled: &cancelled,
                    max_bytes: budget::DECODED_BYTES,
                };
                let held = directory.capacity();
                if let Err(cause) = work.allocation(held) {
                    return (Next::Complete(error(&Error::Work(cause))), directory);
                }
                let work = analysis::topics::Work {
                    max_bytes: work.max_bytes.saturating_sub(held),
                    ..work
                };
                let answer = file(input, &directory, &work);
                (answer, directory)
            },
        )
        .await?;
        match result {
            None => Ok(dispatch::deadline()),
            Some(((Next::Complete(answer), _directory), _permit)) => Ok(answer),
            Some(((Next::Analysis(refresh), directory), permit)) => analysis::report::Request {
                app: self.app,
                identity: self.identity,
                client: self.client,
                asking: self.asking,
                directory,
                deadline,
                cancelled: self.cancelled,
            }
            .run(refresh, permit)
            .await
            .map(|result| result.unwrap_or_else(|cause| error(&cause))),
        }
    }
}

fn file(input: Request, directory: &Path, work: &analysis::topics::Work<'_>) -> Next {
    let answer = match input {
        Request::Document(input) => {
            documents::service::execute(*input, directory, jiff::Timestamp::now(), work)
                .and_then(|response| documents::service::encode(&response, work))
                .unwrap_or_else(|cause| document_error(&cause))
        }
        Request::Questions(input) => questions::execute(input, directory, work)
            .unwrap_or_else(|cause| questions::error(&cause)),
        Request::Report(input) => {
            match service::execute(*input, directory, jiff::Timestamp::now(), work) {
                Ok(service::Outcome::Complete(response)) => {
                    service::encode(&response, work).unwrap_or_else(|cause| report_error(&cause))
                }
                Ok(service::Outcome::NeedsAnalysis(refresh)) => {
                    if let Err(cause) = service::handoff_bytes(&refresh, work).and_then(|held| {
                        work.allocation(held.saturating_add(size_of::<Next>()))
                            .map_err(Into::into)
                    }) {
                        return Next::Complete(report_error(&cause));
                    }
                    return Next::Analysis(refresh);
                }
                Err(cause) => report_error(&cause),
            }
        }
    };
    Next::Complete(answer)
}

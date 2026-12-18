//! A versioned interchange for agent chats, read from each exporter's inbox.
//! Exporters describe history; Mash alone supplies scan authority, source
//! stamps, machine identity, upload sequences and acknowledgements.
pub mod format;
mod read;
mod report;
pub(crate) mod resume;
mod source;

pub use read::{Export, MessageValidation, decode};
pub use report::{Problem, Report};
pub use source::{discover, parse};

/// Read a legacy inbox source with the same stamp and append-prefix checks
/// used before the pipe cutover.
#[tracing::instrument(name = "parse_source", skip_all, fields(attempts = tracing::field::Empty))]
pub fn parse_with_retries(
    source: &crate::HistorySource,
    stamp: &mut crate::SourceStamp,
    kept: Option<&crate::resume::Kept>,
) -> Result<crate::ParsedFile, crate::AppError> {
    crate::resume::retry(source, stamp, |path, stamp| match kept {
        Some(kept) => resume::parse(path, stamp, kept).map(|(parsed, _)| parsed),
        None => parse(path),
    })
}

#[cfg(test)]
mod resume_tests;
#[cfg(test)]
mod tests;

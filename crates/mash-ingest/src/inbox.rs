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

#[cfg(test)]
mod resume_tests;
#[cfg(test)]
mod tests;

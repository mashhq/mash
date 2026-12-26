//! The versioned interchange format custom connectors speak: a bounded
//! snapshot or append log from one named exporter, decoded and validated
//! before any of it enters history. Exporters describe history; Mash alone
//! supplies scan authority, source stamps, machine identity, upload
//! sequences and acknowledgements.
pub mod format;
mod read;
mod report;

pub use read::{Export, MessageValidation, decode};
pub use report::{Problem, Report};

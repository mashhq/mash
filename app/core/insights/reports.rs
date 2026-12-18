//! Saved report definitions share the query engine's versioned contract.
#[cfg(test)]
use super::Chart;
pub use mash_protocol::insights::reports::*;
#[path = "report_runtime.rs"]
mod runtime;
pub(super) use runtime::run;

#[cfg(test)]
#[path = "report_preservation_tests.rs"]
mod preservation_tests;

//! Service-side analytical SQL over scoped canonical logical views.
pub mod builder;
#[cfg(test)]
mod builder_budget_tests;
mod builder_execution;
#[cfg(test)]
mod codex_tool_name_tests;
#[cfg(test)]
mod continuity_tests;
mod dataset;
pub mod declarative;
mod derived_coverage;
#[cfg(test)]
mod derived_duration_tests;
#[cfg(test)]
mod errors_tests;
mod execution;
mod failure;
pub mod graph;
pub mod logged;
#[cfg(test)]
mod memory_tests;
#[cfg(test)]
pub(super) mod message_analytics_tests;
#[cfg(test)]
mod node_tests;
mod output;
mod parameters;
#[cfg(test)]
mod payload_lookup_tests;
#[cfg(test)]
mod payload_tests;
#[cfg(test)]
mod plan_cache_tests;
#[cfg(test)]
mod planning_tests;
mod provenance;
#[cfg(test)]
mod reads_tests;
#[cfg(test)]
mod reflection_fingerprint_tests;
mod schema;
mod security;
#[cfg(test)]
mod security_tests;
mod selection;
pub use security::AnalyticsSession;
mod source;
#[cfg(test)]
mod source_tests;
mod source_types;
pub mod sql;
#[cfg(test)]
pub(in crate::history) mod tests;
#[cfg(test)]
mod turn_scope_tests;
mod types;
#[cfg(test)]
mod usage_tests;
pub use builder_execution::{BuilderResponse, BuilderTiming, bound_result_rows, encoded_size};
pub use dataset::*;
pub use mash_silver::tool_activity::{DurationStatus, PairingStatus, ToolCall};
pub use schema::schema;
pub use selection::{ChatRef, QueryScope, Selection, Text, TurnRef};
pub use source_types::*;
pub use types::{Column, FieldCoverage, Limits, Provenance, Query, ResultSet, Scalar};

/// One row that changes whenever anything a period's reflection reads changes:
/// its dialogue messages, the chats they belong to and which machine each
/// source is. Not coverage, which flips while a machine publishes.
/// Counts and order-independent hash sums, read through the scoped logical
/// tables like any query; run it with the period as the selection's bounds.
pub const REFLECTION_FINGERPRINT: &str = include_str!("analytics/reflection_fingerprint.sql");

/// The memory a period's reflection reads, with `$from` and `$to` as its
/// bounds and no selection, which would keep only records saved in chats with
/// selected messages: every record first saved in the period, withdrawn in
/// it, or on either side of a supersession made in it, at its current
/// revision, with one message it cites while its evidence holds.
pub const REFLECTION_MEMORY: &str = include_str!("analytics/reflection_memory.sql");

/// The supersessions made in the period, read like [`REFLECTION_MEMORY`].
pub const REFLECTION_MEMORY_LINKS: &str = include_str!("analytics/reflection_memory_links.sql");

/// The ten records agents asked for most in the period, most first, each as
/// [`REFLECTION_MEMORY`] reads a record, then how often it was asked for and
/// the asking agents' names, one a line. From the usage log, so only as far
/// back as it reaches; the hook's showings and the dashboard's reads are not
/// asked reads.
pub const REFLECTION_MEMORY_READS: &str = include_str!("analytics/reflection_memory_reads.sql");

const SCOPE: &str = include_str!("analytics/scope.sql");
const TOOLS: &str = include_str!("analytics/tools.sql");

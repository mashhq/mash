//! The analytics query language clients and the service share: logical
//! datasets and selections, the query builder that compiles a request to
//! SQL, the checker every analytical SQL statement passes, and the queries a
//! reflection runs. The service runs them over scoped canonical logical views
//! (`mash-history`).
pub mod builder;
mod builder_response;
mod dataset;
pub mod declarative;
pub mod evidence;
pub mod graph;
pub mod history_evidence;
pub mod logged;
pub mod project_tools;
mod schema;
mod selection;
mod source_types;
pub mod sql;
mod types;
pub use builder_response::{BuilderResponse, BuilderTiming, bound_result_rows, encoded_size};
pub use dataset::*;
pub use mash_ingest::tool_activity::{DurationStatus, PairingStatus, ToolCall};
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

//! Service-side analytical SQL over scoped canonical logical views.
pub mod declarative;
mod execution;
mod output;
mod parameters;
mod provenance;
pub mod sql;
#[cfg(test)]
mod tests;
mod types;
pub use types::{Column, Limits, Provenance, Query, ResultSet, Scalar};

const SCOPE: &str = include_str!("analytics/scope.sql");
const TOOLS: &str = include_str!("analytics/tools.sql");

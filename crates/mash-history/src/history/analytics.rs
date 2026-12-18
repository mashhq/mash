//! Service-side analytical SQL over scoped canonical logical views. The
//! query language, shared with clients, is `mash_protocol::analytics`.
pub use mash_protocol::analytics::*;

#[cfg(test)]
mod builder_budget_tests;
mod builder_execution;
#[cfg(test)]
mod builder_tests;
#[cfg(test)]
mod citation_join_tests;
#[cfg(test)]
mod codex_tool_name_tests;
#[cfg(test)]
mod continuity_tests;
mod derived_coverage;
#[cfg(test)]
mod derived_duration_tests;
#[cfg(test)]
mod errors_tests;
mod execution;
mod failure;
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
mod security;
#[cfg(test)]
mod security_tests;
mod trace;
pub use security::AnalyticsSession;
mod source;
mod topic_selection;
pub use topic_selection::{
    SelectedDialogueMember, SelectedDialogueTopic, SelectedDialogueTopics, TopicFreshness,
};
#[cfg(test)]
mod source_tests;
#[cfg(test)]
pub(in crate::history) mod tests;
#[cfg(test)]
mod turn_scope_tests;
#[cfg(test)]
mod usage_tests;

const SCOPE: &str = include_str!("analytics/scope.sql");
const TOOLS: &str = include_str!("analytics/tools.sql");

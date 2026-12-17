//! Shared numerical response envelope, including its reflection response.
mod timeline;
use super::ResultSet;
use super::analysis::{
    Cluster, Coverage, FocusExcluded, Guidance, Member, PreparationChanges, PreparedUnit,
    ProjectTimeline, Projection, Provenance, ScoreKind, Text, Topic, Unit,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Result {
    Preview {
        source_revision: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<crate::analytics::QueryScope>,
        #[serde(default, skip_serializing_if = "is_zero")]
        excluded_undated_messages: u64,
        #[serde(default, skip_serializing_if = "is_zero")]
        excluded_automated_messages: u64,
        unit: Unit,
        text: Text,
        coverage: Coverage,
        sources: Vec<crate::analytics::Source>,
        /// What the runtime says about the selection; it always sends the list.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<String>,
        #[serde(default)]
        preparation_changes: PreparationChanges,
    },
    Prepare {
        source_revision: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<crate::analytics::QueryScope>,
        #[serde(default, skip_serializing_if = "is_zero")]
        excluded_undated_messages: u64,
        #[serde(default, skip_serializing_if = "is_zero")]
        excluded_automated_messages: u64,
        unit: Unit,
        text: Text,
        coverage: Coverage,
        sources: Vec<crate::analytics::Source>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        warnings: Vec<String>,
        units: Vec<PreparedUnit>,
        #[serde(default)]
        acknowledgement_excluded: Vec<PreparedUnit>,
        #[serde(default)]
        guidance: Vec<Guidance>,
        #[serde(default)]
        preparation_changes: PreparationChanges,
    },
    Topics {
        format_version: u32,
        run_id: String,
        unit: Unit,
        text: Text,
        topics: Vec<Topic>,
        units: Vec<Member>,
        topic_weights: BTreeMap<String, Vec<f64>>,
        coverage: Coverage,
        provenance: Provenance,
        warnings: Vec<String>,
        charts: BTreeMap<String, ResultSet>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phases: Option<Box<ProjectTimeline>>,
        #[serde(default)]
        score_kind: ScoreKind,
        #[serde(default)]
        unclassified: Vec<Member>,
        #[serde(default)]
        acknowledgement_excluded: Vec<Member>,
        #[serde(default)]
        focus_excluded: Vec<FocusExcluded>,
        #[serde(default)]
        preparation_changes: PreparationChanges,
    },
    Clusters {
        format_version: u32,
        run_id: String,
        unit: Unit,
        text: Text,
        clusters: Vec<Cluster>,
        ungrouped_count: u64,
        membership: Vec<Member>,
        coverage: Coverage,
        provenance: Provenance,
        warnings: Vec<String>,
        charts: BTreeMap<String, ResultSet>,
        #[serde(default)]
        projection: Projection,
        #[serde(default)]
        acknowledgement_excluded: Vec<Member>,
        #[serde(default)]
        focus_excluded: Vec<FocusExcluded>,
        #[serde(default)]
        preparation_changes: PreparationChanges,
    },
    ReflectionResult(Box<super::reflection::Reflection>),
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "Serde skip predicates receive references"
)]
fn is_zero(value: &u64) -> bool {
    *value == 0
}

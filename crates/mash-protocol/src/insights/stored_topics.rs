//! Selected reads of one stored dialogue hierarchy, independent of legacy fits.
use crate::analytics::{QueryScope, Source};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StoredTopicsQuery")]
pub struct Query {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    #[serde(default)]
    pub selection: QueryScope,
}

impl Query {
    pub fn validate(&self) -> std::result::Result<(), crate::AppError> {
        self.selection.validate()?;
        if self.nodes.as_ref().is_some_and(|nodes| nodes.len() > 1024) {
            return Err(crate::AppError::usage(
                "select at most 1024 authorized machines",
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "StoredTopicsKind")]
pub enum Kind {
    StoredTopics,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "StoredTopicFreshness")]
pub enum Freshness {
    Current,
    Stale,
    Missing,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "StoredTopicEmbeddings")]
pub enum Embeddings {
    Installed,
    Unavailable { message: String },
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StoredTopicMethods")]
pub struct Methods {
    /// Unknown when this binary cannot certify the stored recipe.
    pub grouping: Option<String>,
    pub preparation: Option<String>,
    pub keywords: Option<String>,
    pub embedding: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StoredDialogueTopic")]
pub struct Topic {
    pub id: String,
    pub level: u32,
    pub parent_id: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub chats: u64,
    pub turns: u64,
    /// Recomputed from selected canonical members, never the global centroid.
    pub centroid: Vec<f32>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StoredDialogueMember")]
pub struct Member {
    pub node: String,
    pub source_id: String,
    pub chat_id: String,
    pub turn_id: String,
    pub message_ids: Vec<String>,
    /// None means this processed dialogue input was an outlier.
    pub topic_id: Option<String>,
    pub title: String,
    /// Earliest selected contributing dialogue message, if dated.
    pub timestamp: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StoredTopicCoverage")]
pub struct Coverage {
    pub selected_turns: u64,
    pub processed_turns: u64,
    pub classified_turns: u64,
    pub outlier_turns: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StoredTopicsResult")]
pub struct Result {
    pub kind: Kind,
    pub format_version: u32,
    pub scope: QueryScope,
    pub source_revision: String,
    pub sources: Vec<Source>,
    pub generation: i64,
    pub recipe: Option<String>,
    pub freshness: Freshness,
    pub embeddings: Embeddings,
    pub methods: Methods,
    pub topics: Vec<Topic>,
    pub members: Vec<Member>,
    pub coverage: Coverage,
    pub warnings: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_topics_are_explicit_reads_and_do_not_reinterpret_legacy_fits() {
        let query: Query = serde_json::from_str(r#"{"selection":{"start":0,"end":1000}}"#).unwrap();
        query.validate().unwrap();
        assert!(serde_json::from_str::<Query>(r#"{"topic_count":8}"#).is_err());
        let legacy: crate::insights::analysis::Options =
            serde_json::from_str(r#"{"action":"topics"}"#).unwrap();
        assert_eq!(
            legacy.controls.topic_algorithm,
            crate::insights::analysis::TopicAlgorithm::Nmf
        );
        assert!(legacy.controls.uses_retired_topic_model(legacy.action));
        assert!(
            serde_json::from_str::<crate::insights::analysis_result::Result>(
                r#"{"kind":"stored_topics"}"#
            )
            .is_err()
        );
    }

    #[test]
    fn stored_topics_refuse_invalid_scopes_and_unbounded_node_rosters() {
        let mut query = Query::default();
        query.selection.start = Some(1000);
        query.selection.end = Some(0);
        assert!(query.validate().is_err());
        query.selection = QueryScope::default();
        query.nodes = Some(vec!["machine".into(); 1025]);
        assert!(query.validate().is_err());
    }
}

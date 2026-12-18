//! Bounded analytical settings shared by dashboard, MCP and saved reports.
use super::{Action, GroupCount};
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TopicAlgorithm {
    // Historical vocabulary/default, retained to decode existing reports and clients.
    #[default]
    Nmf,
    // Historical vocabulary; new fitting is retired.
    Lda,
    Bertopic,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClusterAlgorithm {
    #[default]
    Auto,
    Semantic,
    Hdbscan,
    Kmeans,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionMethod {
    #[default]
    Pca,
    Tsne,
    Umap,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AcknowledgementMode {
    #[default]
    Keep,
    Exclude,
    Context,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    #[schemars(length(min = 1, max = 4000))]
    pub description: String,
    #[schemars(range(min = 0, max = 1))]
    #[serde(default = "focus_threshold")]
    pub min_similarity: f64,
}

const fn focus_threshold() -> f64 {
    0.35
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Category {
    #[schemars(length(min = 1, max = 128))]
    pub id: String,
    #[schemars(length(min = 1, max = 200))]
    pub name: String,
    #[schemars(length(min = 1, max = 4000))]
    pub description: String,
    #[serde(default)]
    #[schemars(length(max = 20))]
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Qualification {
    #[schemars(range(min = 1, max = 100_000))]
    pub min_units: u32,
    #[schemars(range(min = 1, max = 100_000))]
    pub min_chats: u32,
    #[schemars(range(min = 0, max = 100_000))]
    pub min_days: u32,
    #[schemars(range(min = 0, max = 100_000))]
    pub min_projects: u32,
    #[schemars(range(min = 0, max = 1))]
    pub min_weight: f64,
}

impl Default for Qualification {
    fn default() -> Self {
        Self {
            min_units: 1,
            min_chats: 1,
            min_days: 0,
            min_projects: 0,
            min_weight: 0.0,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent analytical and label exclusion switches in the shared wire contract"
)]
pub struct Controls {
    /// NMF/LDA and the absent-field NMF default are historical decode vocabulary.
    /// Attempts to fit them are refused; supplied categories take precedence.
    pub topic_algorithm: TopicAlgorithm,
    pub cluster_algorithm: ClusterAlgorithm,
    #[schemars(range(min = 2, max = 100_000))]
    pub min_cluster_size: Option<u32>,
    #[schemars(range(min = 1, max = 100_000))]
    pub min_samples: Option<u32>,
    pub projection: ProjectionMethod,
    /// Exclude chats marked as subagents by their canonical provider metadata.
    pub exclude_subagents: bool,
    /// Remove normalized paragraphs repeated in at least three selected chats.
    pub exclude_repeated_paragraphs: bool,
    /// Remove complete standalone side-sessions-event notices from analytical text.
    pub exclude_runtime_notices: bool,
    pub acknowledgement_mode: AcknowledgementMode,
    #[schemars(range(min = 0, max = 1))]
    pub keyword_diversity: f64,
    #[schemars(length(max = 100))]
    pub exclude_terms: Vec<String>,
    pub exclude_paths: bool,
    #[schemars(length(max = 100))]
    pub label_exclude_terms: Vec<String>,
    pub label_exclude_paths: bool,
    pub focus: Option<Focus>,
    #[schemars(length(max = 50))]
    pub categories: Vec<Category>,
    #[schemars(range(min = 0, max = 1))]
    pub category_threshold: f64,
    pub qualification: Qualification,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            topic_algorithm: TopicAlgorithm::default(),
            cluster_algorithm: ClusterAlgorithm::default(),
            min_cluster_size: None,
            min_samples: None,
            projection: ProjectionMethod::default(),
            exclude_subagents: false,
            exclude_repeated_paragraphs: false,
            exclude_runtime_notices: false,
            acknowledgement_mode: AcknowledgementMode::default(),
            keyword_diversity: 0.0,
            exclude_terms: Vec::new(),
            exclude_paths: false,
            label_exclude_terms: Vec::new(),
            label_exclude_paths: false,
            focus: None,
            categories: Vec::new(),
            category_threshold: 0.35,
            qualification: Qualification::default(),
        }
    }
}

impl Controls {
    /// A legacy request asks to fit another catalog rather than read stored IDs.
    pub fn uses_retired_catalog_fit(&self, action: Action) -> bool {
        action == Action::Clusters || (action == Action::Topics && self.categories.is_empty())
    }

    /// Categories do not execute the historical topic-model setting.
    pub fn uses_retired_topic_model(&self, action: Action) -> bool {
        action == Action::Topics
            && self.categories.is_empty()
            && matches!(
                self.topic_algorithm,
                TopicAlgorithm::Nmf | TopicAlgorithm::Lda
            )
    }

    pub fn requires_embeddings(&self, action: Action) -> bool {
        action == Action::Clusters
            || (action == Action::Topics
                && (self.topic_algorithm == TopicAlgorithm::Bertopic
                    || self.focus.is_some()
                    || !self.categories.is_empty()))
    }

    pub fn validate(&self, action: Action, count: &GroupCount) -> Result<(), AppError> {
        let qualification = &self.qualification;
        if !valid_terms(&self.exclude_terms) || !valid_terms(&self.label_exclude_terms) {
            return Err(AppError::usage(
                "exclusion lists require at most 100 nonblank terms of 1–200 characters",
            ));
        }
        if !(1..=100_000).contains(&qualification.min_chats)
            || !(1..=100_000).contains(&qualification.min_units)
            || qualification.min_days > 100_000
            || qualification.min_projects > 100_000
            || !threshold(qualification.min_weight)
            || !threshold(self.category_threshold)
            || !threshold(self.keyword_diversity)
            || self
                .min_cluster_size
                .is_some_and(|value| !(2..=100_000).contains(&value))
            || self
                .min_samples
                .is_some_and(|value| !(1..=100_000).contains(&value))
        {
            return Err(AppError::usage(
                "analysis support counts or thresholds are outside their bounds",
            ));
        }
        if self.focus.as_ref().is_some_and(|focus| {
            !bounded_text(&focus.description, 4000) || !threshold(focus.min_similarity)
        }) {
            return Err(AppError::usage(
                "analysis focus requires a nonblank description of at most 4000 characters and a finite similarity in [0,1]",
            ));
        }
        validate_categories(&self.categories)?;
        if action == Action::Clusters {
            self.validate_clustering(count)?;
        }
        Ok(())
    }

    fn validate_clustering(&self, count: &GroupCount) -> Result<(), AppError> {
        let fixed = matches!(count, GroupCount::Fixed(_));
        if !self.categories.is_empty()
            || (matches!(
                self.cluster_algorithm,
                ClusterAlgorithm::Hdbscan | ClusterAlgorithm::Semantic
            ) && fixed)
            || (self.cluster_algorithm == ClusterAlgorithm::Kmeans && !fixed)
            || (fixed && (self.min_cluster_size.is_some() || self.min_samples.is_some()))
        {
            return Err(AppError::usage(
                "clusters require automatic semantic clustering or HDBSCAN, or fixed-count KMeans; categories belong to topics and density controls require automatic clustering",
            ));
        }
        Ok(())
    }
}

fn validate_categories(categories: &[Category]) -> Result<(), AppError> {
    let mut ids = HashSet::new();
    if categories.len() > 50
        || categories.iter().any(|category| {
            !bounded_text(&category.id, 128)
                || category.id.chars().any(char::is_control)
                || !ids.insert(&category.id)
                || !bounded_text(&category.name, 200)
                || !bounded_text(&category.description, 4000)
                || category.examples.len() > 20
                || category
                    .examples
                    .iter()
                    .any(|example| !bounded_text(example, 2000))
        })
    {
        return Err(AppError::usage(
            "categories require at most 50 unique nonblank IDs, names and descriptions with bounded examples",
        ));
    }
    Ok(())
}

fn valid_terms(terms: &[String]) -> bool {
    terms.len() <= 100 && terms.iter().all(|term| bounded_text(term, 200))
}

fn threshold(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

fn bounded_text(value: &str, maximum: usize) -> bool {
    !value.trim().is_empty() && value.chars().count() <= maximum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_models_preserve_legacy_decoding_without_becoming_new_fits() {
        let legacy: Controls = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.topic_algorithm, TopicAlgorithm::Nmf);
        for algorithm in [TopicAlgorithm::Nmf, TopicAlgorithm::Lda] {
            let controls = Controls {
                topic_algorithm: algorithm,
                ..legacy.clone()
            };
            assert!(controls.uses_retired_topic_model(Action::Topics));
            assert!(!controls.uses_retired_topic_model(Action::Prepare));
            assert!(!controls.uses_retired_topic_model(Action::Clusters));
            let restored: Controls =
                serde_json::from_value(serde_json::to_value(&controls).unwrap()).unwrap();
            assert_eq!(restored.topic_algorithm, algorithm);
        }
        let controls = Controls {
            topic_algorithm: TopicAlgorithm::Bertopic,
            ..legacy
        };
        assert!(!controls.uses_retired_topic_model(Action::Topics));
    }

    #[test]
    fn analytics_bertopic_requires_embeddings_only_for_fitting() {
        for algorithm in [
            TopicAlgorithm::Nmf,
            TopicAlgorithm::Lda,
            TopicAlgorithm::Bertopic,
        ] {
            let controls = Controls {
                topic_algorithm: algorithm,
                ..Controls::default()
            };
            assert_eq!(
                controls.requires_embeddings(Action::Topics),
                algorithm == TopicAlgorithm::Bertopic
            );
            assert!(controls.requires_embeddings(Action::Clusters));
            assert!(!controls.requires_embeddings(Action::Preview));
            assert!(!controls.requires_embeddings(Action::Prepare));
        }
    }

    #[test]
    fn analytics_embedding_requirement_includes_focus_and_categories() {
        let mut controls = Controls::default();
        assert!(controls.requires_embeddings(Action::Clusters));
        assert!(!controls.requires_embeddings(Action::Topics));
        controls.focus = Some(Focus {
            description: "Search".into(),
            min_similarity: 0.3,
        });
        assert!(controls.requires_embeddings(Action::Topics));
        assert!(!controls.requires_embeddings(Action::Preview));
        assert!(!controls.requires_embeddings(Action::Prepare));
        controls.focus = None;
        controls.categories.push(Category {
            id: "search".into(),
            name: "Search".into(),
            description: "Search".into(),
            examples: Vec::new(),
        });
        assert!(controls.requires_embeddings(Action::Topics));
        assert!(!controls.requires_embeddings(Action::Preview));
    }
}

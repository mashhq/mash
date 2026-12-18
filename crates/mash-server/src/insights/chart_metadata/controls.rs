//! Reuse canonical controls after applying the legacy focus default at ingress.
use mash_protocol::insights::analysis::{self, Action, GroupCount};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Default, Serialize)]
#[serde(transparent)]
pub(in crate::insights) struct Controls(pub(in crate::insights) analysis::Controls);

#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "legacy input carries independent analysis switches"
)]
struct Input {
    topic_algorithm: analysis::TopicAlgorithm,
    cluster_algorithm: analysis::ClusterAlgorithm,
    min_cluster_size: Option<u32>,
    min_samples: Option<u32>,
    projection: analysis::ProjectionMethod,
    exclude_subagents: bool,
    exclude_repeated_paragraphs: bool,
    exclude_runtime_notices: bool,
    acknowledgement_mode: analysis::AcknowledgementMode,
    exclude_terms: Vec<String>,
    exclude_paths: bool,
    label_exclude_terms: Vec<String>,
    label_exclude_paths: bool,
    keyword_diversity: f64,
    #[serde(deserialize_with = "super::objects::optional")]
    focus: Option<Focus>,
    #[serde(deserialize_with = "super::objects::many")]
    categories: Vec<analysis::Category>,
    category_threshold: f64,
    #[serde(deserialize_with = "super::objects::one")]
    qualification: analysis::Qualification,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Focus {
    description: String,
    #[serde(default = "threshold")]
    min_similarity: f64,
}

fn threshold() -> f64 {
    0.35
}

impl Default for Input {
    fn default() -> Self {
        let value = analysis::Controls::default();
        Self {
            topic_algorithm: value.topic_algorithm,
            cluster_algorithm: value.cluster_algorithm,
            min_cluster_size: value.min_cluster_size,
            min_samples: value.min_samples,
            projection: value.projection,
            exclude_subagents: value.exclude_subagents,
            exclude_repeated_paragraphs: value.exclude_repeated_paragraphs,
            exclude_runtime_notices: value.exclude_runtime_notices,
            acknowledgement_mode: value.acknowledgement_mode,
            exclude_terms: value.exclude_terms,
            exclude_paths: value.exclude_paths,
            label_exclude_terms: value.label_exclude_terms,
            label_exclude_paths: value.label_exclude_paths,
            keyword_diversity: value.keyword_diversity,
            focus: None,
            categories: value.categories,
            category_threshold: value.category_threshold,
            qualification: value.qualification,
        }
    }
}

impl From<Input> for Controls {
    fn from(value: Input) -> Self {
        Self(analysis::Controls {
            topic_algorithm: value.topic_algorithm,
            cluster_algorithm: value.cluster_algorithm,
            min_cluster_size: value.min_cluster_size,
            min_samples: value.min_samples,
            projection: value.projection,
            exclude_subagents: value.exclude_subagents,
            exclude_repeated_paragraphs: value.exclude_repeated_paragraphs,
            exclude_runtime_notices: value.exclude_runtime_notices,
            acknowledgement_mode: value.acknowledgement_mode,
            exclude_terms: value.exclude_terms,
            exclude_paths: value.exclude_paths,
            label_exclude_terms: value.label_exclude_terms,
            label_exclude_paths: value.label_exclude_paths,
            keyword_diversity: value.keyword_diversity,
            focus: value.focus.map(|focus| analysis::Focus {
                description: focus.description,
                min_similarity: focus.min_similarity,
            }),
            categories: value.categories,
            category_threshold: value.category_threshold,
            qualification: value.qualification,
        })
    }
}

impl<'de> Deserialize<'de> for Controls {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        Input::deserialize(decoder).map(Into::into)
    }
}

// Python str.strip includes these C0 separators in addition to Unicode
// White_Space. Keep legacy nonblank checks local rather than changing controls.
fn blank(value: &str) -> bool {
    value
        .chars()
        .all(|ch| ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch))
}

impl Controls {
    pub(super) fn validate(&self, action: Action, count: &GroupCount) -> Result<(), ()> {
        let value = &self.0;
        value.validate(action, count).map_err(|_| ())?;
        if value
            .exclude_terms
            .iter()
            .chain(&value.label_exclude_terms)
            .any(|text| blank(text))
            || value
                .focus
                .as_ref()
                .is_some_and(|focus| blank(&focus.description))
            || value.categories.iter().any(|category| {
                blank(&category.id)
                    || blank(&category.name)
                    || blank(&category.description)
                    || category.examples.iter().any(|text| blank(text))
            })
        {
            return Err(());
        }
        Ok(())
    }
}

pub(super) fn presentation(value: &analysis::AnalysisPresentation) -> Result<(), ()> {
    value.validate().map_err(|_| ())?;
    if value
        .labels
        .iter()
        .any(|entry| blank(&entry.signature) || blank(&entry.label))
        || value.word_colors.iter().any(|entry| blank(&entry.term))
    {
        Err(())
    } else {
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Presentation {
    #[serde(default = "yes")]
    show_ungrouped: bool,
    #[serde(default)]
    show_excluded: bool,
    #[serde(default, deserialize_with = "super::objects::many")]
    labels: Vec<analysis::DisplayLabel>,
    #[serde(default)]
    wordcloud_color_mode: analysis::WordcloudColorMode,
    #[serde(default, deserialize_with = "super::objects::many")]
    word_colors: Vec<analysis::WordColor>,
}

fn yes() -> bool {
    true
}

pub(super) fn presentation_input<'de, D: Deserializer<'de>>(
    decoder: D,
) -> Result<analysis::AnalysisPresentation, D::Error> {
    let value: Presentation = super::objects::one(decoder)?;
    Ok(analysis::AnalysisPresentation {
        show_ungrouped: value.show_ungrouped,
        show_excluded: value.show_excluded,
        labels: value.labels,
        wordcloud_color_mode: value.wordcloud_color_mode,
        word_colors: value.word_colors,
    })
}

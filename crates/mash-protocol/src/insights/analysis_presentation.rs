//! Saved display choices carried in analysis provenance.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AnalysisPresentation {
    pub show_ungrouped: bool,
    pub show_excluded: bool,
    #[schemars(length(max = 100))]
    pub labels: Vec<DisplayLabel>,
    pub wordcloud_color_mode: WordcloudColorMode,
    #[schemars(length(max = 100))]
    pub word_colors: Vec<WordColor>,
}

impl Default for AnalysisPresentation {
    fn default() -> Self {
        Self {
            show_ungrouped: true,
            show_excluded: false,
            labels: Vec::new(),
            wordcloud_color_mode: WordcloudColorMode::default(),
            word_colors: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DisplayLabel {
    #[schemars(length(min = 1, max = 256))]
    pub signature: String,
    #[schemars(length(min = 1, max = 200))]
    pub label: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WordcloudColorMode {
    #[default]
    Single,
    Multicolor,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WordColor {
    #[schemars(length(min = 1, max = 200))]
    pub term: String,
    #[schemars(regex(pattern = "^#[0-9A-Fa-f]{6}$"))]
    pub color: String,
}

impl AnalysisPresentation {
    pub fn validate(&self) -> Result<(), crate::AppError> {
        let mut signatures = std::collections::HashSet::new();
        if self.labels.len() > 100
            || self.labels.iter().any(|entry| {
                entry.signature.trim().is_empty()
                    || entry.signature.chars().count() > 256
                    || entry.label.trim().is_empty()
                    || entry.label.chars().count() > 200
                    || !signatures.insert(&entry.signature)
            })
        {
            return Err(crate::AppError::usage(
                "analysis presentation requires at most 100 unique signatures and nonblank labels within their character limits",
            ));
        }
        let mut terms = std::collections::HashSet::new();
        if self.word_colors.len() > 100
            || self.word_colors.iter().any(|entry| {
                entry.term.trim().is_empty()
                    || entry.term.chars().count() > 200
                    || !terms.insert(&entry.term)
                    || entry.color.len() != 7
                    || !entry.color.starts_with('#')
                    || !entry
                        .color
                        .bytes()
                        .skip(1)
                        .all(|byte| byte.is_ascii_hexdigit())
            })
        {
            return Err(crate::AppError::usage(
                "word-cloud colors require at most 100 unique nonblank terms of at most 200 characters and #RRGGBB colors",
            ));
        }
        Ok(())
    }
}

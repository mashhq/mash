//! One independently validated written section of a scoped report.
use super::{areas, topics};
use mash_app::core::insights::{document_sections, reflection};
use mash_app::shared::protocol::wording;
use serde::Deserialize;
mod conversation;
mod scoring;
#[cfg(test)]
pub(in crate::insights) mod tests;
pub(in crate::insights) use conversation::{FreshConversation, correctable, write, write_bounded};

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Draft {
    Summary {
        #[schemars(length(max = 90))]
        headline: String,
        #[schemars(length(max = 400))]
        summary: String,
    },
    Topics {
        #[schemars(length(min = 3, max = 8))]
        topics: Vec<topics::Named>,
        assignments: Vec<topics::Assignment>,
    },
    Priorities {
        #[schemars(schema_with = "super::schema::area_taggings")]
        areas: Vec<areas::Tagging>,
    },
    Observations {
        #[schemars(length(min = 1, max = 3))]
        observations: Vec<reflection::Observation>,
    },
    Projects {
        projects: Vec<reflection::ProjectHabits>,
    },
    Friction {
        #[schemars(length(min = 1, max = 3))]
        frictions: Vec<reflection::Friction>,
    },
    Automations {
        #[schemars(length(max = 4))]
        automations: Vec<areas::Proposed>,
    },
    Questions {
        #[schemars(length(min = 2, max = 3))]
        questions: Vec<reflection::Question>,
    },
    TimePattern {
        #[schemars(length(max = 160))]
        time_pattern: Option<String>,
        time_pattern_icon: Option<mash_app::records::TopicIcon>,
    },
}

impl Draft {
    pub(super) fn measured(
        self,
        context: &reflection::Context,
    ) -> Result<document_sections::Draft, String> {
        use document_sections::Draft as Saved;
        let saved = match self {
            Self::Summary { headline, summary } => {
                // Strict model decoding can stop at the schema's character
                // limit in the middle of a word while reporting success.
                if summary.chars().count() >= 400
                    && summary
                        .trim_end()
                        .chars()
                        .last()
                        .is_some_and(char::is_alphanumeric)
                {
                    return Err("summary ends at its length limit mid-sentence; return a shorter complete summary".into());
                }
                Saved::Summary { headline, summary }
            }
            Self::Topics {
                topics: named,
                assignments,
            } => Saved::Topics {
                topics: topics::topics(named, &assignments, context)?,
            },
            Self::Priorities { areas: tags } => Saved::Priorities {
                areas: areas::areas(&tags, context).map_err(|errors| errors.join("\n"))?,
            },
            Self::Observations { observations } => Saved::Observations { observations },
            Self::Projects { projects } => Saved::Projects { projects },
            Self::Friction { frictions } => Saved::Friction { frictions },
            Self::Automations { automations } => Saved::Automations {
                automations: areas::automations(automations, context)
                    .map_err(|errors| errors.join("\n"))?,
            },
            Self::Questions { questions } => Saved::Questions { questions },
            Self::TimePattern {
                time_pattern,
                time_pattern_icon,
            } => Saved::TimePattern {
                time_pattern,
                time_pattern_icon,
            },
        };
        let gendered: Vec<String> = saved
            .prose()
            .iter()
            .filter_map(|(field, text)| wording::gendered(field, text))
            .collect();
        if gendered.is_empty() {
            Ok(saved)
        } else {
            Err(gendered.join("\n"))
        }
    }
}

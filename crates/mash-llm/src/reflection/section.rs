//! Decode and measure an untrusted section before native report validation.
use super::{areas, schema, topics};
use mash_model::AppError;
use mash_protocol::{
    insights::{document_sections, documents::ReportSectionKind, reflection},
    shared::protocol::wording,
};
use serde::Deserialize;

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
        #[schemars(schema_with = "schema::area_taggings")]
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
        time_pattern_icon: Option<mash_model::topic_icon::TopicIcon>,
    },
}

impl Draft {
    fn measured(self, context: &reflection::Context) -> Result<document_sections::Draft, String> {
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

pub fn measured(
    text: &str,
    kind: ReportSectionKind,
    context: &reflection::Context,
) -> Result<document_sections::Draft, AppError> {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let draft: Draft = serde_path_to_error::deserialize(&mut deserializer)
        .map_err(|error| AppError::usage(format!("Section draft: {error}")))?;
    deserializer
        .end()
        .map_err(|_| AppError::usage("Section draft: return only one JSON object."))?;
    let draft = draft
        .measured(context)
        .map_err(|error| AppError::usage(format!("Section draft: {error}")))?;
    if draft.kind() != kind {
        return Err(AppError::usage("Section draft: wrong section kind."));
    }
    Ok(draft)
}

pub fn correctable(error: &AppError) -> bool {
    error.error.message.contains("invalid_writeup")
        || error.error.message.starts_with("Section draft:")
}

pub fn draft_shaped(text: &str) -> bool {
    use serde_json::Value;
    // A fenced draft is still a draft, even though saving requires bare JSON.
    let text = text
        .trim_start()
        .strip_prefix("```")
        .and_then(|fenced| fenced.split_once('\n'))
        .map_or(text, |(_, body)| body);
    let Some(Ok(Value::Object(fields))) = serde_json::Deserializer::from_str(text)
        .into_iter::<Value>()
        .next()
    else {
        return false;
    };
    [
        "kind",
        "headline",
        "summary",
        "topics",
        "assignments",
        "areas",
        "observations",
        "projects",
        "frictions",
        "automations",
        "questions",
        "time_pattern",
        "time_pattern_icon",
    ]
    .iter()
    .any(|field| fields.contains_key(*field))
}

#[cfg(test)]
#[test]
fn incomplete_and_fenced_objects_still_count_as_drafts() {
    for text in [
        r#"{"kind":"summary"}"#,
        r#"{"headline":5}"#,
        "```json\n{\"kind\":\"summary\"}\n```",
    ] {
        assert!(draft_shaped(text), "{text}");
    }
    for text in ["", "I cannot answer", "[]", "{}"] {
        assert!(!draft_shaped(text), "{text}");
    }
}

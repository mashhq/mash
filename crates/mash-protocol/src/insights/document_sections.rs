//! Written report-section wire leaves shared by service and clients.
use super::reflection;
use mash_model::topic_icon::TopicIcon;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
#[schemars(rename = "ReportSectionWriting")]
pub enum WritingStatus {
    Idle,
    Writing {
        attempt: String,
        started_at: String,
    },
    Complete {
        attempt: String,
        at: String,
    },
    Failed {
        attempt: String,
        reason: String,
        at: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportSectionKind {
    Summary,
    Numbers,
    Activity,
    ChatMap,
    Topics,
    Priorities,
    Observations,
    Projects,
    Friction,
    Automations,
    Questions,
    TimePattern,
    Memories,
    LeanedOn,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ReportSectionDraft")]
pub enum Draft {
    Summary {
        headline: String,
        summary: String,
    },
    Topics {
        topics: Vec<reflection::Topic>,
    },
    Priorities {
        areas: Vec<reflection::AreaTag>,
    },
    Observations {
        observations: Vec<reflection::Observation>,
    },
    Projects {
        projects: Vec<reflection::ProjectHabits>,
    },
    Friction {
        frictions: Vec<reflection::Friction>,
    },
    Automations {
        automations: Vec<reflection::Automation>,
    },
    Questions {
        questions: Vec<reflection::Question>,
    },
    TimePattern {
        time_pattern: Option<String>,
        time_pattern_icon: Option<TopicIcon>,
    },
}

impl Draft {
    pub fn kind(&self) -> ReportSectionKind {
        use ReportSectionKind as Kind;
        match self {
            Self::Summary { .. } => Kind::Summary,
            Self::Topics { .. } => Kind::Topics,
            Self::Priorities { .. } => Kind::Priorities,
            Self::Observations { .. } => Kind::Observations,
            Self::Projects { .. } => Kind::Projects,
            Self::Friction { .. } => Kind::Friction,
            Self::Automations { .. } => Kind::Automations,
            Self::Questions { .. } => Kind::Questions,
            Self::TimePattern { .. } => Kind::TimePattern,
        }
    }

    /// The prose Mashy wrote in this section, each named by its field:
    /// never the quotes it copied from chats, which are their own words.
    pub fn prose(&self) -> Vec<(String, String)> {
        let mut prose = Vec::new();
        let mut add = |field: String, text: &str| prose.push((field, text.to_owned()));
        match self {
            Self::Summary { headline, summary } => {
                add("headline".into(), headline);
                add("summary".into(), summary);
            }
            Self::Topics { topics } => {
                for (index, topic) in topics.iter().enumerate() {
                    add(format!("topics[{index}].name"), &topic.name);
                    add(format!("topics[{index}].description"), &topic.description);
                }
            }
            Self::Priorities { .. } => {}
            Self::Observations { observations } => {
                observed(&mut add, "observations", observations);
            }
            Self::Projects { projects } => {
                for (index, project) in projects.iter().enumerate() {
                    observed(
                        &mut add,
                        &format!("projects[{index}].tendencies"),
                        &project.tendencies,
                    );
                }
            }
            Self::Friction { frictions } => {
                for (index, friction) in frictions.iter().enumerate() {
                    let field = format!("frictions[{index}]");
                    add(format!("{field}.title"), &friction.title);
                    add(format!("{field}.detail"), &friction.detail);
                    add(format!("{field}.fix.title"), &friction.fix.title);
                    add(format!("{field}.fix.detail"), &friction.fix.detail);
                    for (action, done) in friction.fix.actions.iter().enumerate() {
                        if let reflection::Action::Memory { statement } = done {
                            add(
                                format!("{field}.fix.actions[{action}].statement"),
                                statement,
                            );
                        }
                    }
                }
            }
            Self::Automations { automations } => {
                for (index, automation) in automations.iter().enumerate() {
                    let field = format!("automations[{index}]");
                    add(format!("{field}.instruction"), &automation.instruction);
                    add(
                        format!("{field}.automation.title"),
                        &automation.automation.title,
                    );
                    add(
                        format!("{field}.automation.detail"),
                        &automation.automation.detail,
                    );
                }
            }
            Self::Questions { questions } => {
                for (index, question) in questions.iter().enumerate() {
                    add(format!("questions[{index}].text"), &question.text);
                }
            }
            Self::TimePattern { time_pattern, .. } => {
                if let Some(time_pattern) = time_pattern {
                    add("time_pattern".into(), time_pattern);
                }
            }
        }
        prose
    }
}

fn observed(
    add: &mut impl FnMut(String, &str),
    field: &str,
    observations: &[reflection::Observation],
) {
    for (index, observation) in observations.iter().enumerate() {
        add(format!("{field}[{index}].title"), &observation.title);
        add(format!("{field}[{index}].detail"), &observation.detail);
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionProvenance")]
pub struct Provenance {
    pub period: reflection::Period,
    pub source_revision: String,
    pub generated_by: reflection::Generator,
    pub generated_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionRecordRef")]
pub struct RecordRef {
    pub source_id: String,
    pub record_id: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SavedReportSection")]
pub struct Saved {
    pub format_version: u32,
    pub scope_key: String,
    pub provenance: Provenance,
    pub content: Draft,
    pub history_fingerprint: String,
    pub chats: Vec<reflection::ChatRef>,
    pub records: Vec<RecordRef>,
    pub memory_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ReportSectionState")]
pub enum State {
    Current,
    Stale,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionResult")]
pub struct SectionResult {
    pub state: State,
    pub saved: Saved,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReportSectionRead")]
pub struct SectionRead {
    pub id: String,
    pub kind: ReportSectionKind,
    pub result: Option<SectionResult>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "DocumentRead")]
pub struct Page {
    pub context: reflection::Context,
    pub memory_fingerprint: Option<String>,
    pub sections: Vec<SectionRead>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Lookup {
    ReadChat {
        source_id: String,
        chat_id: String,
        message_id: Option<String>,
    },
    /// Literal case-insensitive phrase search, not semantic search.
    Search { query: String, by: Option<Speaker> },
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    Reader,
    Agent,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Excerpt {
    pub source_id: String,
    pub chat_id: String,
    pub message_id: String,
    pub role: crate::role::Role,
    pub text: String,
    pub clipped: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct LookupResult {
    pub messages: Vec<Excerpt>,
    pub more: bool,
}

//! The vocabulary of `chat_facets`: what a chat set out to do, how it ended,
//! where it got stuck, and the choices the person made in it. Each fact is
//! one claim, one sentence and the message it rests on.
use serde::{Deserialize, Serialize};

/// Declares a closed vocabulary stored by its snake-case names.
macro_rules! vocabulary {
    ($(#[$doc:meta])* $name:ident { $($(#[$item:meta])* $variant:ident = $text:literal,)+ }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$item])* $variant,)+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                }
            }

            pub fn parse(text: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.as_str() == text)
            }
        }
    };
}

vocabulary! {
    /// What the person set out to do in the chat.
    Goal {
        BuildFeature = "build_feature",
        FixBug = "fix_bug",
        Refactor = "refactor",
        Investigate = "investigate",
        Review = "review",
        Test = "test",
        Document = "document",
        DeployRelease = "deploy_release",
        ConfigureTooling = "configure_tooling",
        Research = "research",
        PlanDesign = "plan_design",
        AnalyzeData = "analyze_data",
        Other = "other",
    }
}

vocabulary! {
    /// Where the chat got to.
    Outcome {
        /// What was asked for was finished.
        Done = "done",
        /// Some of it was finished.
        Partly = "partly",
        /// The person dropped it.
        Abandoned = "abandoned",
        /// Something outside the chat stopped it.
        Blocked = "blocked",
        /// The chat does not show how it ended.
        Unclear = "unclear",
    }
}

vocabulary! {
    /// What kind of choice the person made or confirmed.
    ChoiceKind {
        /// How something should look, read or behave for its users.
        Design = "design",
        /// A language, library, tool, service or platform.
        Technology = "technology",
        /// How the work is done: steps, checks, order, conventions.
        Process = "process",
    }
}

/// What one fact claims.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "facet", rename_all = "snake_case", deny_unknown_fields)]
pub enum Claim {
    Goal {
        category: Goal,
    },
    Outcome {
        value: Outcome,
    },
    Friction,
    Choice {
        kind: ChoiceKind,
        subject: String,
    },
    /// What the chat was about, as a short noun phrase of 2 to 6 words.
    Topic {
        phrase: String,
    },
}

impl Claim {
    /// The facet it belongs to, as stored.
    pub const fn facet(&self) -> &'static str {
        match self {
            Self::Goal { .. } => "goal",
            Self::Outcome { .. } => "outcome",
            Self::Friction => "friction",
            Self::Choice { .. } => "choice",
            Self::Topic { .. } => "topic",
        }
    }

    /// Its value from the facet's vocabulary, as stored.
    pub const fn value(&self) -> Option<&'static str> {
        match self {
            Self::Goal { category } => Some(category.as_str()),
            Self::Outcome { value } => Some(value.as_str()),
            Self::Friction | Self::Topic { .. } => None,
            Self::Choice { kind, .. } => Some(kind.as_str()),
        }
    }

    /// What a choice is about.
    pub fn subject(&self) -> Option<&str> {
        match self {
            Self::Choice { subject, .. } => Some(subject),
            Self::Topic { phrase } => Some(phrase),
            _ => None,
        }
    }

    /// The claim a stored row holds, if this build knows its words.
    pub fn from_row(facet: &str, value: Option<&str>, subject: Option<&str>) -> Option<Self> {
        Some(match facet {
            "goal" => Self::Goal {
                category: Goal::parse(value?)?,
            },
            "outcome" => Self::Outcome {
                value: Outcome::parse(value?)?,
            },
            "friction" => Self::Friction,
            "choice" => Self::Choice {
                kind: ChoiceKind::parse(value?)?,
                subject: subject?.to_owned(),
            },
            "topic" => Self::Topic {
                phrase: subject?.to_owned(),
            },
            _ => return None,
        })
    }
}

/// One claim about a chat, in one sentence, and the message it rests on
/// with the words of it that show it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub claim: Claim,
    pub statement: String,
    pub message_id: String,
    pub quote: String,
    /// The chapter items the claim rests on, `<chapter's first
    /// message>#<item>`, when it was written over chapter notes; its
    /// message and quote are then those of the first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stored_claim_reads_back_as_itself() {
        let mut claims = vec![Claim::Friction];
        claims.extend(Goal::ALL.iter().map(|&category| Claim::Goal { category }));
        claims.extend(Outcome::ALL.iter().map(|&value| Claim::Outcome { value }));
        claims.extend(ChoiceKind::ALL.iter().map(|&kind| Claim::Choice {
            kind,
            subject: "PostgreSQL".into(),
        }));
        claims.push(Claim::Topic {
            phrase: "delta ingestion protocol".into(),
        });
        for claim in claims {
            let read = Claim::from_row(claim.facet(), claim.value(), claim.subject());
            assert_eq!(read.as_ref(), Some(&claim));
            let json = serde_json::to_value(&claim).unwrap();
            assert_eq!(json["facet"], claim.facet());
        }
        assert_eq!(Claim::from_row("goal", Some("invented"), None), None);
        assert_eq!(Claim::from_row("mood", None, None), None);
    }
}

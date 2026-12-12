//! The person's decisions about projects, written from any machine of the
//! group. Each names the state it wants, so sending one twice changes
//! nothing the second time.
use super::{Colour, Identifier, Reference, Source};
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ProjectChange")]
pub enum Change {
    /// A new project with no identifiers yet.
    Create {
        name: String,
        #[serde(default)]
        colour: Option<Colour>,
        #[serde(default)]
        icon: Option<String>,
    },
    Rename {
        project: String,
        name: String,
    },
    /// Set the colour and icon; null clears one.
    Restyle {
        project: String,
        #[serde(default)]
        colour: Option<Colour>,
        #[serde(default)]
        icon: Option<String>,
    },
    /// Make an identifier this project's, wherever it was.
    Attach {
        project: String,
        identifier: Identifier,
    },
    /// Take an identifier out of its project. Mash remembers and never
    /// attaches it there again by itself.
    Detach {
        identifier: Identifier,
    },
    /// Move every identifier of `from` to `into`. `from` keeps its name and
    /// style for `restore`.
    Merge {
        from: String,
        into: String,
    },
    /// Undo a merge: the identifiers that moved and are still there return.
    Restore {
        project: String,
    },
    /// A new project holding these identifiers of `project`.
    Split {
        project: String,
        identifiers: Vec<Identifier>,
        name: String,
    },
    /// Answer a suggestion with no: the two stay apart and are not suggested
    /// again.
    KeepSeparate {
        identifier: Identifier,
        other: Identifier,
    },
    /// Forget that answer.
    AskAgain {
        identifier: Identifier,
        other: Identifier,
    },
}

impl Change {
    /// The identifiers the change names.
    pub fn identifiers(&self) -> Vec<&Identifier> {
        match self {
            Self::Attach { identifier, .. } | Self::Detach { identifier } => vec![identifier],
            Self::Split { identifiers, .. } => identifiers.iter().collect(),
            Self::KeepSeparate { identifier, other } | Self::AskAgain { identifier, other } => {
                vec![identifier, other]
            }
            Self::Create { .. }
            | Self::Rename { .. }
            | Self::Restyle { .. }
            | Self::Merge { .. }
            | Self::Restore { .. } => Vec::new(),
        }
    }

    pub const fn name(&self) -> &'static str {
        match self {
            Self::Create { .. } => "create",
            Self::Rename { .. } => "rename",
            Self::Restyle { .. } => "restyle",
            Self::Attach { .. } => "attach",
            Self::Detach { .. } => "detach",
            Self::Merge { .. } => "merge",
            Self::Restore { .. } => "restore",
            Self::Split { .. } => "split",
            Self::KeepSeparate { .. } => "keep_separate",
            Self::AskAgain { .. } => "ask_again",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectChanged")]
pub struct Changed {
    /// The project the change left: the one created, kept or restored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<Reference>,
    /// False when everything already was as asked.
    pub changed: bool,
    pub revision: i64,
}

/// One identifier a decision moved, with where it was before, so the inverse
/// is exact at any later time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub identifier: Identifier,
    /// The project it belonged to before; none when it had none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<super::Reason>,
}

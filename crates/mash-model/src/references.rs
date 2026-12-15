//! Exact identifiers derived from dialogue and allowlisted tool shapes.
use serde::{Deserialize, Serialize};

mod checkouts;
mod command;
mod dialogue;
mod extract;
mod files;
pub(crate) mod shell;
mod tool;
pub use checkouts::Place;
pub use extract::{Chat, Message, extract};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
    clap::ValueEnum,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ChatReferenceKind")]
pub enum Kind {
    PullRequest,
    Issue,
    Commit,
    File,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PullRequest => "pull_request",
            Self::Issue => "issue",
            Self::Commit => "commit",
            Self::File => "file",
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ChatReferenceRelation")]
pub enum Relation {
    Made,
    Edited,
    Read,
    Mentioned,
}

impl Relation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Made => "made",
            Self::Edited => "edited",
            Self::Read => "read",
            Self::Mentioned => "mentioned",
        }
    }
}

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ChatReference")]
pub struct Reference {
    pub message_id: String,
    pub kind: Kind,
    pub repository: String,
    pub key: String,
    pub relation: Relation,
}

/// A checked filter; files match a whole path suffix, commits a hex prefix.
pub struct Filter {
    pub kind: Kind,
    pub key: String,
}

impl Filter {
    pub fn new(kind: Kind, key: &str) -> Result<Self, crate::AppError> {
        let invalid = || {
            crate::AppError::usage(
                "reference requires a GitHub owner/repo#number or URL, a 7–40 hex commit prefix, or a relative file path without ..",
            )
        };
        if key.is_empty() || key.len() > 2048 || key.contains(char::is_control) {
            return Err(invalid());
        }
        let key = match kind {
            Kind::Commit if sha(key) => key.to_ascii_lowercase(),
            Kind::File => files::relative(key).ok_or_else(invalid)?,
            Kind::PullRequest | Kind::Issue => {
                if let Some((found, repository, number)) = dialogue::github(key) {
                    if found != kind {
                        return Err(invalid());
                    }
                    format!("{repository}#{number}")
                } else {
                    let (repository, number) = key.rsplit_once('#').ok_or_else(invalid)?;
                    let repository = crate::project::address(repository)
                        .filter(|r| r.starts_with("github.com/"))
                        .ok_or_else(invalid)?;
                    let number = number
                        .parse::<u64>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(invalid)?;
                    format!("{repository}#{number}")
                }
            }
            Kind::Commit => return Err(invalid()),
        };
        Ok(Self { kind, key })
    }
}

fn sha(text: &str) -> bool {
    (7..=40).contains(&text.len()) && text.bytes().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests;

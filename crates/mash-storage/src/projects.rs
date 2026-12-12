//! Projects: what memory (and, later, chats) belongs to. A project's key is
//! its repository address in one spelling. An alias makes an earlier address
//! of the repository, a fork, or a folder on one machine part of a project.
//! Nothing is stored on a chat or a record: a read resolves its scope
//! through the aliases, and removing an alias undoes it.
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::AppError;
use crate::records::Scope;
use mash_model::topic_icon::TopicIcon;

pub mod aliases;
pub mod chats;

pub use aliases::Aliases;

/// Which kind of thing identifies a project.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ProjectIdentifierKind")]
pub enum Kind {
    Repository,
    Folder,
}

impl Kind {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Repository => "repository",
            Self::Folder => "folder",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "repository" => Some(Self::Repository),
            "folder" => Some(Self::Folder),
            _ => None,
        }
    }
}

/// An identifier as it is stored and compared: a repository address key,
/// which names no machine, or a folder key on one machine.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub kind: Kind,
    /// The machine of a folder; empty for a repository.
    pub node: String,
    pub value: String,
}

impl Key {
    /// The key of a repository address in any spelling.
    pub fn repository(address: &str) -> Option<Self> {
        mash_model::project::address(address).map(|value| Self {
            kind: Kind::Repository,
            node: String::new(),
            value,
        })
    }

    /// The key of an absolute folder on one machine.
    pub fn folder(node: &str, path: &str) -> Option<Self> {
        mash_model::project::folder(path).map(|value| Self {
            kind: Kind::Folder,
            node: node.into(),
            value,
        })
    }

    /// A project's key as answers show it: the address, or `machine:path`
    /// for a folder.
    pub fn label(&self) -> String {
        match self.kind {
            Kind::Repository => self.value.clone(),
            Kind::Folder => format!("{}:{}", self.node, self.value),
        }
    }

    /// The key a stored label names.
    pub fn of_label(label: &str) -> Option<Self> {
        let folder = label.split_once(':').filter(|(node, path)| {
            // `https://…` is an address, not a machine called `https`.
            !node.is_empty()
                && !node.contains('/')
                && !path.starts_with("//")
                && mash_model::project::folder(path).is_some()
        });
        match folder {
            Some((node, path)) => Self::folder(node, path),
            None => Self::repository(label),
        }
    }

    /// What a project nobody named is called: its repository's name, or
    /// its folder's.
    pub fn name(&self) -> &str {
        match self.kind {
            Kind::Repository => mash_model::project::name(&self.value),
            Kind::Folder => mash_model::project::folder_name(&self.value),
        }
    }

    /// What a record's scope names, saved on `node`: a repository, a folder
    /// of that machine, or nothing a project is known by.
    pub fn of_scope(scope: &Scope, node: &str) -> Option<Self> {
        match scope {
            Scope::Repository { identity } => Self::repository(identity),
            Scope::LocalProject { path } => Self::folder(node, path),
            Scope::Personal | Scope::Chat { .. } => None,
        }
    }
}

/// An identifier as callers name it and answers show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ProjectIdentifier")]
pub enum Identifier {
    /// A repository address in any spelling; answers give its key, such as
    /// `github.com/owner/name`.
    Repository { address: String },
    /// An absolute folder on one machine.
    Folder { node_id: String, path: String },
}

impl Identifier {
    pub fn key(&self) -> Result<Key, AppError> {
        match self {
            Self::Repository { address } => Key::repository(address),
            Self::Folder { node_id, path } if !node_id.is_empty() && node_id.len() <= 128 => {
                Key::folder(node_id, path)
            }
            Self::Folder { .. } => None,
        }
        .ok_or_else(|| {
            AppError::usage(
                "a project identifier is a repository address or a machine and an absolute folder",
            )
        })
    }
}

impl From<&Key> for Identifier {
    fn from(key: &Key) -> Self {
        match key.kind {
            Kind::Repository => Self::Repository {
                address: key.value.clone(),
            },
            Kind::Folder => Self::Folder {
                node_id: key.node.clone(),
                path: key.value.clone(),
            },
        }
    }
}

/// Whether Mash's rules or the person attached something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ProjectSource")]
pub enum Source {
    Detected,
    Confirmed,
}

impl Source {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Detected => "detected",
            Self::Confirmed => "confirmed",
        }
    }

    pub fn parse(name: &str) -> Self {
        if name == "confirmed" {
            Self::Confirmed
        } else {
            Self::Detected
        }
    }
}

/// A colour from the dashboard's palette roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectColour")]
pub enum Colour {
    #[serde(rename = "chart-1")]
    Chart1,
    #[serde(rename = "chart-2")]
    Chart2,
    #[serde(rename = "chart-3")]
    Chart3,
    #[serde(rename = "chart-4")]
    Chart4,
    #[serde(rename = "chart-5")]
    Chart5,
    #[serde(rename = "chart-6")]
    Chart6,
    #[serde(rename = "chart-7")]
    Chart7,
    #[serde(rename = "chart-8")]
    Chart8,
}

impl Colour {
    pub fn name(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    pub fn parse(name: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(name.into())).ok()
    }
}

/// A project as it appears beside a record: its key, and the name, colour
/// and icon the person gave it. Without a name it is called after its
/// repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectReference")]
pub struct Reference {
    /// The repository address key, such as `github.com/owner/name`, or
    /// `machine:path` for a project that is a folder.
    pub key: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<Colour>,
    /// One of the fixed list of topic icons.
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
}

impl Reference {
    /// A project nobody named.
    pub fn unnamed(key: &Key) -> Self {
        Self {
            key: key.label(),
            name: key.name().to_owned(),
            colour: None,
            icon: None,
        }
    }
}

/// One alias: an earlier address, a fork or a folder that belongs to a
/// project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectAlias")]
pub struct Alias {
    pub identifier: Identifier,
    /// `detected` for a rename Mash saw; `confirmed` for one the person made.
    pub source: Source,
    /// Unix milliseconds.
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Project {
    pub key: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<Colour>,
    #[serde(default, skip_serializing_if = "TopicIcon::unset")]
    pub icon: Option<TopicIcon>,
    /// What else it is known by: earlier addresses first, then folders.
    pub aliases: Vec<Alias>,
    /// Chats and live records under its key or any alias, across the group.
    pub chats: u64,
    pub records: u64,
}

impl Project {
    pub fn reference(&self) -> Reference {
        Reference {
            key: self.key.clone(),
            name: self.name.clone(),
            colour: self.colour,
            icon: self.icon,
        }
    }
}

/// A folder whose chats ran under repository addresses that are not one
/// project: worth a look, and joined only by the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectCase")]
pub struct Case {
    pub node_id: String,
    pub folder: String,
    /// The projects seen there, the one of the newest chat last.
    pub projects: Vec<Seen>,
}

/// One project a folder was seen under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectSeen")]
pub struct Seen {
    pub key: String,
    /// Live records saved under it or its aliases.
    pub records: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ProjectListRequest")]
pub struct List {}

/// The most projects, and the most cases, one answer carries.
pub const LIMIT: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectListing")]
pub struct Listing {
    /// Most records first.
    pub projects: Vec<Project>,
    /// Folders seen under addresses that are not one project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cases: Vec<Case>,
    /// More exist than the answer carries.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// Where a client is: the checkout it runs in, read with the user's own
/// `git`. The machine is the one the request's credential names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ProjectPlace")]
pub struct Place {
    /// The checkout's top folder.
    pub folder: String,
    /// The main checkout, when `folder` is a linked Git worktree of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_folder: Option<String>,
    /// The address of the `origin` remote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// The project a place belongs to.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectObserved")]
pub struct Observed {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<Reference>,
    /// The other repository addresses that are part of it: where earlier
    /// memory was saved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
}

/// One of the person's decisions about a project, from any machine of the
/// group. Each names the state it wants, so sending it twice is safe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schemars(rename = "ProjectChange")]
pub enum Change {
    /// Make an address or a folder part of a project: one alias.
    Join {
        identifier: Identifier,
        /// The project: its repository address in any spelling, or a
        /// folder for a project without a repository, such as the folder a
        /// moved folder now is.
        project: Identifier,
    },
    /// Remove an alias. An address Mash joined by itself then stands alone
    /// and is not joined again.
    Detach { identifier: Identifier },
    /// Set the project's name, colour and icon; null clears one.
    Describe {
        project: Identifier,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        colour: Option<Colour>,
        #[serde(default)]
        icon: Option<TopicIcon>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectChanged")]
pub struct Changed {
    /// The project the change concerned, as it is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<Reference>,
    /// False when everything already was as asked.
    pub changed: bool,
}

pub fn valid_name(name: &str) -> Result<String, AppError> {
    let name = name.trim();
    if name.is_empty() || name.len() > 120 || name.chars().any(char::is_control) {
        return Err(AppError::usage(
            "a project name is 1 to 120 bytes on one line",
        ));
    }
    Ok(name.to_owned())
}

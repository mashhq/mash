//! Projects: one named thing that chats and memory belong to, known by its
//! identifiers. A repository address identifies it on every machine, a folder
//! on one. What a client uploaded is never rewritten: the service derives
//! each chat's and record's project from these identifiers.
use rmcp::schemars::{self, JsonSchema};
use serde::{Deserialize, Serialize};

use crate::AppError;
use crate::records::Scope;

pub mod changes;
pub mod rules;

pub use changes::{Change, Changed};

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

/// Why an identifier is attached. The list grows: a value this build does
/// not know reads as `unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ProjectAttachReason")]
pub enum Reason {
    /// The first time this address was seen; it began the project.
    FirstSeen,
    /// A chat ran in this folder under the project's address.
    SeenWithRepository,
    /// A new address in a folder of the project that kept the repository's
    /// name or owner: a rename or a transfer.
    SameFolder,
    /// A client reported this folder as a checkout of the project's address.
    Checkout,
    /// The person attached it.
    Person,
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl Reason {
    pub const fn name(self) -> &'static str {
        match self {
            Self::FirstSeen => "first_seen",
            Self::SeenWithRepository => "seen_with_repository",
            Self::SameFolder => "same_folder",
            Self::Checkout => "checkout",
            Self::Person => "person",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(name: &str) -> Self {
        serde_json::from_value(serde_json::Value::String(name.into())).unwrap_or(Self::Unknown)
    }
}

/// Why two identifiers may be one project. Never a name alone. The list
/// grows: a value this build does not know reads as `unknown`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ProjectEvidence")]
pub enum Evidence {
    /// One checkout has both addresses as remotes, as a fork has its upstream.
    OtherRemote,
    /// The folder's address changed and kept neither name nor owner.
    PreviousAddress,
    /// A chat ran in a folder of one project under the address of another.
    SameFolderTwoProjects,
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

impl Evidence {
    pub const fn name(self) -> &'static str {
        match self {
            Self::OtherRemote => "other_remote",
            Self::PreviousAddress => "previous_address",
            Self::SameFolderTwoProjects => "same_folder_two_projects",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(name: &str) -> Self {
        serde_json::from_value(serde_json::Value::String(name.into())).unwrap_or(Self::Unknown)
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
    /// The colours Mash gives by itself, in order.
    pub const DEFAULTS: [Self; 6] = [
        Self::Chart1,
        Self::Chart2,
        Self::Chart3,
        Self::Chart4,
        Self::Chart5,
        Self::Chart6,
    ];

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

/// A project as it appears beside a chat or a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectReference")]
pub struct Reference {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<Colour>,
    /// A name from the fixed list of topic icons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// One identifier of a project, with how it came to be attached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectAttached")]
pub struct Attached {
    pub identifier: Identifier,
    pub source: Source,
    pub reason: Reason,
    /// Unix milliseconds.
    pub attached_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<Colour>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Repository addresses first, then folders by machine.
    pub identifiers: Vec<Attached>,
    /// Chats and live records that belong to it, across the group.
    pub chats: u64,
    pub records: u64,
    pub created_at: i64,
    pub updated_at: i64,
    /// The project this one was merged into; its identifiers moved there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_into: Option<String>,
}

impl Project {
    pub fn reference(&self) -> Reference {
        Reference {
            id: self.id.clone(),
            name: self.name.clone(),
            colour: self.colour,
            icon: self.icon.clone(),
        }
    }
}

/// Two identifiers that may be one project, for the person to join or keep
/// separate. Nothing is joined until they say so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectSuggestion")]
pub struct Suggestion {
    pub reason: Evidence,
    pub identifier: Identifier,
    pub project: Reference,
    pub other: Identifier,
    pub other_project: Reference,
    /// When the two were first seen together (Unix ms).
    pub since: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ProjectListRequest")]
pub struct List {
    /// Also list projects that were merged into another.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_merged: bool,
}

/// The most projects one answer carries.
pub const LIMIT: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectListing")]
pub struct Listing {
    /// Most active first.
    pub projects: Vec<Project>,
    pub suggestions: Vec<Suggestion>,
    /// More projects exist than the answer carries.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    /// Rises with every change to a project or to what belongs to one.
    pub revision: i64,
}

/// Where a client is: the checkout it runs in, read with the user's own
/// `git`. The machine is the one the request's credential names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ProjectPlace")]
pub struct Place {
    /// The checkout's top folder, or the working folder outside Git.
    pub folder: String,
    /// The main checkout, when `folder` is a linked Git worktree of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_folder: Option<String>,
    /// The address of the `origin` remote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The other remotes' addresses, at most eight.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = 8))]
    pub remotes: Vec<String>,
}

/// The project a place belongs to, once the rules have seen it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProjectObserved")]
pub struct Observed {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<Reference>,
    /// The project's other repository addresses: where earlier memory was
    /// saved.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
    /// Open suggestions that name this project.
    #[serde(default)]
    pub suggestions: usize,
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

/// An icon name as the fixed list spells them: lowercase words and hyphens.
pub fn valid_icon(icon: &str) -> Result<(), AppError> {
    if icon.is_empty()
        || icon.len() > 48
        || !icon
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(AppError::usage(
            "a project icon is a name from the list of topic icons",
        ));
    }
    Ok(())
}

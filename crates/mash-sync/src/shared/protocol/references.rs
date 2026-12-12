//! One chat's typed references: the pull requests, issues, commits and files
//! it made, edited, read or mentioned, each with its evidence message.
use mash_model::references::Reference;
use serde::{Deserialize, Serialize};

/// The most references one answer carries; a chat with more says so.
pub const LIMIT: usize = 2000;

/// Ask for one chat's references.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ChatReferencesRequest")]
pub struct Request {
    pub node_id: String,
    pub chat_id: String,
}

/// A chat's references in the order its evidence messages appear. Empty
/// when nothing in it named one; a missing reference is not proof that the
/// chat never touched it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatReferences {
    pub chat_id: String,
    pub references: Vec<Reference>,
    /// The chat has more than these.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

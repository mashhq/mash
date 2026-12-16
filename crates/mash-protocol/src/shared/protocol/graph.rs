//! The graph explorer's reads: one node's neighbourhood, and nodes found by
//! their label, over the links Mash already stores (`graph_edges` and
//! `graph_nodes`, logical analytics views over the scoped history). Bounded:
//! never the whole graph.
use crate::history::analytics::{FieldCoverage, QueryScope};
use serde::{Deserialize, Serialize};

/// Neighbours shown per kind of link and direction by default, and at most.
pub const DEFAULT_LIMIT: u32 = 12;
pub const MAX_LIMIT: u32 = 50;
/// Nodes a find answers at most.
pub const MAX_FOUND: u32 = 50;

/// What a node is.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Deserialize,
    Serialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "GraphNodeKind")]
pub enum NodeKind {
    Project,
    Chat,
    Chapter,
    Topic,
    Subject,
    PullRequest,
    Issue,
    Commit,
    File,
    Memory,
}

impl NodeKind {
    pub const ALL: [Self; 10] = [
        Self::Project,
        Self::Chat,
        Self::Chapter,
        Self::Topic,
        Self::Subject,
        Self::PullRequest,
        Self::Issue,
        Self::Commit,
        Self::File,
        Self::Memory,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Chat => "chat",
            Self::Chapter => "chapter",
            Self::Topic => "topic",
            Self::Subject => "subject",
            Self::PullRequest => "pull_request",
            Self::Issue => "issue",
            Self::Commit => "commit",
            Self::File => "file",
            Self::Memory => "memory",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

/// What links two nodes.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Deserialize,
    Serialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "GraphRelation")]
pub enum Relation {
    /// A chat to its project.
    InProject,
    /// A chapter to its chat.
    ChapterOf,
    /// A chat or chapter to the subject of a choice it made.
    Choice,
    /// A chat to a pull request, issue, commit or file it named.
    References,
    /// A chat to the base topic of one of its topic phrases.
    InTopic,
    /// A topic to its parent.
    Within,
    /// A memory to a chat its current revision cites.
    Cites,
    Supersedes,
    Supports,
    Contradicts,
}

impl Relation {
    pub const ALL: [Self; 10] = [
        Self::InProject,
        Self::ChapterOf,
        Self::Choice,
        Self::References,
        Self::InTopic,
        Self::Within,
        Self::Cites,
        Self::Supersedes,
        Self::Supports,
        Self::Contradicts,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InProject => "in_project",
            Self::ChapterOf => "chapter_of",
            Self::Choice => "choice",
            Self::References => "references",
            Self::InTopic => "in_topic",
            Self::Within => "within",
            Self::Cites => "cites",
            Self::Supersedes => "supersedes",
            Self::Supports => "supports",
            Self::Contradicts => "contradicts",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|relation| relation.as_str() == text)
    }
}

/// One node: scope is the machine for chats, chapters and memories, the
/// repository for commits and files, and empty for the rest.
#[derive(
    Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "GraphNodeRef")]
pub struct NodeRef {
    pub kind: NodeKind,
    #[serde(default)]
    pub scope: String,
    pub key: String,
}

/// A node as drawn.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "GraphNode")]
pub struct Node {
    #[serde(flatten)]
    pub id: NodeRef,
    /// A project's name, a chat's title, a chapter's first summary sentence,
    /// a topic's or subject's name, a reference's key, a memory's body;
    /// absent when the selection holds no more of it than the link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A line more: a chat's agent, a chapter's chat title, a topic's
    /// description, a subject's spellings, a repository, a memory's kind and
    /// state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// A topic's level, 0 for a base topic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u32>,
    /// Selected chats under a project, topic, subject or reference.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chats: Option<u64>,
    /// A chat's or chapter's friction moments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friction: Option<u64>,
    /// When a chat started, a memory was saved, a node was last touched
    /// (milliseconds since the epoch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

/// The chat and message a link rests on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "GraphEvidence")]
pub struct Evidence {
    pub node: String,
    pub chat_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
}

/// One link, as stored: from and to keep its direction.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "GraphEdge")]
pub struct Edge {
    pub relation: Relation,
    pub from: NodeRef,
    pub to: NodeRef,
    /// A choice's kind, a reference's strongest relation (made, edited, read,
    /// mentioned), a topic phrase.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<Evidence>,
}

/// Links of one kind and direction that the answer left out.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "GraphMore")]
pub struct More {
    pub relation: Relation,
    /// The kind of node at the other end.
    pub kind: NodeKind,
    /// Whether the focus is the link's from end.
    pub outward: bool,
    pub shown: u32,
    pub total: u64,
}

/// Ask for one node's links.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "GraphNeighbourhoodRequest")]
pub struct Request {
    pub focus: NodeRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    /// The chats a period, projects or agents select, as analytics take it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<QueryScope>,
    /// Neighbours per kind of link and direction (default 12, at most 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Only these kinds of neighbour; all when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<NodeKind>>,
    /// Also count how many selected chats have the derived fields links
    /// come from, which costs more than the links: ask once per start.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub coverage: bool,
}

impl Request {
    pub fn limit(&self) -> u32 {
        self.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
    }
}

/// One node's links and its neighbours.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "GraphNeighbourhood")]
pub struct Neighbourhood {
    /// The focus as the selection holds it; absent when it holds none of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<Node>,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// Kinds of link with more neighbours than were shown.
    pub more: Vec<More>,
    /// How many selected chats have the derived fields links come from,
    /// when asked for.
    pub coverage: Vec<FieldCoverage>,
}

/// Ask for nodes whose label contains a text.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "GraphFindRequest")]
pub struct Find {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<QueryScope>,
    /// Only these kinds; all when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<NodeKind>>,
    /// At most this many (default 20, at most 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Nodes found, those under the most chats first.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[schemars(rename = "GraphFound")]
pub struct Found {
    pub nodes: Vec<Node>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_relations_read_back_as_written() {
        for kind in NodeKind::ALL {
            assert_eq!(NodeKind::parse(kind.as_str()), Some(kind));
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                serde_json::json!(kind.as_str())
            );
        }
        for relation in Relation::ALL {
            assert_eq!(Relation::parse(relation.as_str()), Some(relation));
            assert_eq!(
                serde_json::to_value(relation).unwrap(),
                serde_json::json!(relation.as_str())
            );
        }
        let request = Request {
            focus: NodeRef {
                kind: NodeKind::Chat,
                scope: "n".into(),
                key: "c".into(),
            },
            nodes: None,
            scope: None,
            limit: Some(500),
            kinds: None,
            coverage: false,
        };
        assert_eq!(request.limit(), MAX_LIMIT);
    }
}

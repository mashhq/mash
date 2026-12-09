use super::{Chat, Column, Dataset, Selection, Source};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceQuery {
    pub nodes: Option<Vec<String>>,
    pub selection: Option<Selection>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionQuery {
    pub nodes: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub source_revision: String,
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub sources: Vec<Source>,
    pub chats: Vec<Chat>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Schema {
    pub format_version: u32,
    pub tables: Vec<Table>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub name: String,
    pub description: String,
    pub columns: Vec<Column>,
}

impl Dataset {
    pub(super) fn empty(revision: Revision) -> Self {
        Self {
            format_version: 1,
            source_revision: revision.source_revision,
            sources: revision.sources,
            warnings: Vec::new(),
            chats: Vec::new(),
            messages: Vec::new(),
            tool_calls: Vec::new(),
            turns: Vec::new(),
            memories: Vec::new(),
            evidence: Vec::new(),
            scope: None,
            excluded_undated_messages: 0,
            excluded_automated_messages: 0,
        }
    }
}

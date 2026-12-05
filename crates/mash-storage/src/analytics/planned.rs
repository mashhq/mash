//! Table-aware canonical reads share the full snapshot's transaction and guards.
use super::{AppError, Snapshot, SnapshotScope, Source, digest, reading::Reader, redaction};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AnalyticsTable")]
pub enum Table {
    Sources,
    Chats,
    Messages,
    Turns,
    ToolCalls,
    Memories,
    Evidence,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadPlan {
    pub tables: BTreeSet<Table>,
    #[serde(default)]
    pub selection: Option<SnapshotScope>,
}

impl ReadPlan {
    pub fn validate(&self) -> Result<(), AppError> {
        if let Some(scope) = &self.selection {
            scope.validate()?;
        }
        Ok(())
    }
}

pub fn snapshot_planned(
    database: &Path,
    node: &str,
    policy: redaction::Policy,
    plan: &ReadPlan,
) -> Result<Snapshot, AppError> {
    let mut connection = Connection::open_with_flags(
        database,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(AppError::database)?;
    snapshot_planned_on(&mut connection, node, policy, plan)
}

pub fn snapshot_planned_on(
    connection: &mut Connection,
    node: &str,
    policy: redaction::Policy,
    plan: &ReadPlan,
) -> Result<Snapshot, AppError> {
    plan.validate()?;
    super::snapshot_with_selection(connection, node, policy, None, None, Some(plan))
}

#[derive(Default)]
struct ScopeIds {
    messages: BTreeSet<String>,
    chats: BTreeSet<String>,
    turns: BTreeSet<String>,
}

impl ScopeIds {
    fn insert(&mut self, message: String, chat: String, turn: Option<String>) {
        self.messages.insert(message);
        self.chats.insert(chat);
        self.turns.extend(turn);
    }

    fn json(&self) -> Result<(String, String), AppError> {
        Ok((
            serde_json::to_string(&self.messages)
                .map_err(|error| AppError::usage(error.to_string()))?,
            serde_json::to_string(&self.turns)
                .map_err(|error| AppError::usage(error.to_string()))?,
        ))
    }
}

pub(super) fn read(
    reader: &mut Reader<'_>,
    mut source: Source,
    plan: &ReadPlan,
) -> Result<Snapshot, AppError> {
    let mut loaded = plan.tables.clone();
    loaded.insert(Table::Sources);
    let mut chats = if plan.selection.is_some() || loaded.contains(&Table::Chats) {
        reader.chats()?
    } else {
        Vec::new()
    };
    let scope = plan.selection.as_ref().map(|scope| scope.resolved(&chats));
    let excluded_undated_messages = reader.excluded_undated(scope.as_ref())?;
    let needs_messages = loaded.contains(&Table::Messages) || loaded.contains(&Table::ToolCalls);
    let mut messages = if needs_messages {
        reader.messages(None, scope.as_ref(), loaded.contains(&Table::ToolCalls))?
    } else {
        Vec::new()
    };
    let mut ids = ScopeIds::default();
    if let Some(scope) = &scope {
        if needs_messages {
            for message in &messages {
                ids.insert(
                    message.id.clone(),
                    message.chat_id.clone(),
                    message.turn_id.clone(),
                );
            }
        } else {
            for identity in reader.identities(scope)? {
                ids.insert(identity.id, identity.chat_id, identity.turn_id);
            }
        }
        chats.retain(|chat| ids.chats.contains(&chat.id));
    }
    let selected = scope.as_ref().map(|_| ids.json()).transpose()?;
    let selected_messages = selected.as_ref().map(|(messages, _)| messages.as_str());
    let selected_turns = selected.as_ref().map(|(_, turns)| turns.as_str());
    let tool_calls = if loaded.contains(&Table::ToolCalls) {
        reader.tool_calls()?
    } else {
        Vec::new()
    };
    let turns = if loaded.contains(&Table::Turns) {
        reader.turns(selected_turns)?
    } else {
        Vec::new()
    };
    // Record revisions can change independently of silver_state. Preserve the
    // full reader's canonical digest across plans so subsequent lazy reads can
    // detect forgotten, stale, or edited evidence even for chat-only queries.
    let mut memories = reader.memories(selected_messages)?;
    let mut evidence = reader.evidence(selected_messages)?;
    source.record_revision = digest(&(&memories, &evidence))?;
    if !loaded.contains(&Table::Chats) {
        chats.clear();
    }
    if !loaded.contains(&Table::Messages) {
        messages.clear();
    }
    if !loaded.contains(&Table::Memories) {
        memories.clear();
    }
    if !loaded.contains(&Table::Evidence) {
        evidence.clear();
    }
    let mut snapshot = Snapshot {
        format_version: 1,
        snapshot_id: String::new(),
        sources: vec![source],
        chats,
        messages,
        tool_calls,
        turns,
        memories,
        evidence,
        scope: plan.selection.clone(),
        excluded_undated_messages,
        loaded_tables: Some(loaded),
    };
    snapshot.snapshot_id = digest(&snapshot)?;
    Ok(snapshot)
}

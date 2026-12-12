//! The session-start index: one short line per established record in force,
//! within a line and byte budget, grouped by kind. Everything else stays
//! behind `recall_records` and `get_record`.
use super::super::Kind;
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

/// Lines an index holds when the request names no `limit`.
pub const LINES: usize = 50;
pub const MAX_LINES: usize = 60;
/// Bytes an index holds when the request names no `byte_budget`.
pub const BYTES: usize = 4096;
pub const MAX_BYTES: usize = 8192;
/// Characters of a statement a line keeps.
pub const STATEMENT: usize = 80;
/// Hex digits of a record's digest a line's key keeps.
pub const KEY: usize = 12;
/// How far back an asked read, a confirmation or a review moves a record up.
pub const RECENT_MS: i64 = 90 * 24 * 60 * 60 * 1000;

/// What a recall returns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// Whole records, ranked.
    #[default]
    Records,
    /// One short line per established record in force, grouped by kind:
    /// this scope's before personal ones, then those agents asked for in the
    /// last 90 days, then those the person confirmed or reviewed in that
    /// time, then newest first. Never candidates, stale, inactive or
    /// conflicted records. Takes no `query`, `file` or `include_review`;
    /// `limit` is 1..60 lines (default 50) and `byte_budget` 1024..8192
    /// (default 4096).
    Index,
}

impl Format {
    pub const fn is_records(&self) -> bool {
        matches!(self, Self::Records)
    }
}

/// The heading an index line is listed under, in the order they are shown:
/// the person's word before the agent's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Decisions,
    Preferences,
    Notes,
    AgentDecisions,
}

impl Group {
    pub const fn heading(self) -> &'static str {
        match self {
            Self::Decisions => "Decisions:",
            Self::Preferences => "Preferences:",
            Self::Notes => "Notes:",
            Self::AgentDecisions => "Decisions the agent made itself:",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Line {
    pub id: String,
    /// The short form of `id` the line shows; `get_record` takes it as `id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// The machine that saved it, when that is not the one asking: read the
    /// record with `get_record` and this `node_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    pub kind: Kind,
    /// A decision the agent made itself, not the person's word.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_decided: bool,
    /// The statement on one line, cut to 80 characters with an ellipsis.
    pub statement: String,
    /// Since when it holds (Unix ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<i64>,
}

impl Line {
    /// A line for `statement`, flattened and cut on a character boundary.
    pub fn new(id: String, kind: Kind, statement: &str) -> Self {
        let flat = statement.split_whitespace().collect::<Vec<_>>().join(" ");
        let statement = if flat.chars().count() > STATEMENT {
            let mut cut: String = flat.chars().take(STATEMENT - 1).collect();
            cut.push('…');
            cut
        } else {
            flat
        };
        Self {
            key: key(&id),
            id,
            node_id: None,
            kind,
            agent_decided: false,
            statement,
            valid_from: None,
        }
    }

    pub const fn group(&self) -> Group {
        match self.kind {
            Kind::Decision if self.agent_decided => Group::AgentDecisions,
            Kind::Decision => Group::Decisions,
            Kind::Preference => Group::Preferences,
            Kind::Note => Group::Notes,
        }
    }

    /// The line as agents are shown it under its group's heading, the form
    /// the byte budget measures: `- [KEY] "statement" (saved on NODE)`. The
    /// statement is quoted as a JSON string, so archived text cannot end its
    /// own line or pass for anything but data.
    pub fn text(&self) -> String {
        let statement = serde_json::Value::from(self.statement.as_str());
        let shown = self.key.as_deref().unwrap_or(&self.id);
        let mut text = format!("- [{shown}] {statement}");
        if let Some(node) = &self.node_id {
            text.push_str(" (saved on ");
            text.push_str(node);
            text.push(')');
        }
        text
    }
}

/// The first hex digits of a record ID's digest, `record/OWNER/DIGEST`;
/// none for an ID of another form, which the line shows whole.
pub fn key(id: &str) -> Option<String> {
    let digest = id.strip_prefix("record/")?.rsplit_once('/')?.1;
    let short = digest.get(..KEY)?;
    short
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        .then(|| short.to_owned())
}

/// Whether `id` is a line's key rather than a whole record ID: lowercase hex,
/// from the key's length up to a whole digest.
pub fn is_key(id: &str) -> bool {
    (KEY..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// What places a record in the index, before its budget applies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Standing {
    /// A personal record, listed after the scope's own.
    pub personal: bool,
    /// Times agents asked for it in the last 90 days, and the latest.
    pub asked: u64,
    pub last_asked_at: Option<i64>,
    /// The person's latest confirmation or review of it in the last 90 days.
    pub affirmed_at: Option<i64>,
    /// When its current revision was recorded.
    pub recorded_at: i64,
}

impl Standing {
    /// Records in the order the index lists them: this scope's first; then
    /// those asked for, most asked first; then those affirmed, latest first;
    /// then newest. Equal standings keep the order they came in.
    pub fn arrange<T>(entries: &mut [T], standing: impl Fn(&T) -> Self) {
        entries.sort_by_key(|entry| {
            let it = standing(entry);
            (
                it.personal,
                it.asked == 0,
                Reverse(it.asked),
                Reverse(it.last_asked_at),
                it.affirmed_at.is_none(),
                Reverse(it.affirmed_at),
                Reverse(it.recorded_at),
            )
        });
    }
}

/// The lines as shown: each group's heading before its first line.
pub fn render(lines: &[Line]) -> Vec<String> {
    let mut shown = Vec::with_capacity(lines.len() + 4);
    let mut group = None;
    for line in lines {
        if group != Some(line.group()) {
            group = Some(line.group());
            shown.push(line.group().heading().to_owned());
        }
        shown.push(line.text());
    }
    shown
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Index {
    /// Grouped by kind, each group in the index's order.
    pub lines: Vec<Line>,
    /// Established records in force that the budget left out.
    pub omitted: usize,
    /// Bytes of the lines and their groups' headings as shown, one line
    /// break each.
    pub bytes: usize,
    /// The byte budget the lines were held to.
    pub budget: usize,
    /// Records the index never lists because they are unconfirmed, rest on
    /// changed evidence or conflict with another record.
    pub needs_review: usize,
}

impl Index {
    /// Take `line` when it and, for a group not yet shown, its heading fit
    /// the budget. The budget keeps a prefix of the order: once a line is
    /// left out, nothing after it is listed.
    pub fn admit(&mut self, line: Line, limit: usize) -> bool {
        let heading = if self.lines.iter().any(|shown| shown.group() == line.group()) {
            0
        } else {
            line.group().heading().len() + 1
        };
        let bytes = heading + line.text().len() + 1;
        if self.omitted > 0 || self.lines.len() == limit || self.bytes + bytes > self.budget {
            self.omitted += 1;
            return false;
        }
        self.bytes += bytes;
        self.lines.push(line);
        true
    }

    /// Group the admitted lines by kind, keeping their order in each group.
    pub fn arrange(&mut self) {
        self.lines.sort_by_key(Line::group);
    }
}

#[cfg(test)]
mod tests;

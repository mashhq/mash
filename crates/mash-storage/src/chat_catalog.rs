//! View metadata view: bounded thread discovery over canonical records.
use crate::AppError;
use crate::provider::Provider;
use crate::search_results::ChatMetadata;
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

#[cfg(test)]
mod tests;

#[derive(
    Debug, Clone, Copy, Default, Deserialize, Serialize, clap::ValueEnum, rmcp::schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    UpdatedAt,
    CreatedAt,
    Title,
}

#[derive(
    Debug, Clone, Copy, Default, Deserialize, Serialize, clap::ValueEnum, rmcp::schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Asc,
    #[default]
    Desc,
}

#[derive(Debug, Clone, Deserialize, Serialize, clap::Args, rmcp::schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Request {
    /// Alternatives from the dashboard's single agent picker.
    #[arg(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<crate::search_filter::Agents>,
    #[arg(long, help = "Only chats from this agent (repeatable)")]
    #[serde(deserialize_with = "crate::search_filter::one_or_many")]
    pub provider: Vec<Provider>,
    /// Only chats from these custom exporters; omitted selects every exporter.
    #[arg(
        long = "connector",
        alias = "exporter",
        value_name = "ID",
        help = "Only chats from the named connector (repeatable)"
    )]
    #[serde(
        deserialize_with = "crate::search_filter::one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub exporter: Vec<String>,
    #[arg(
        long,
        help = "Only chats from the named machine, by node ID (repeatable)"
    )]
    #[serde(deserialize_with = "crate::search_filter::one_or_many")]
    pub node: Vec<String>,
    /// Only chats of these projects: a repository address in any spelling
    /// (`owner/name`), a project's name, or `machine:/folder` for one without
    /// a repository, each with every address and folder it is known by; or an
    /// absolute folder for chats recorded in exactly that working directory.
    #[arg(
        long,
        help = "Only chats of this project: its repository address (owner/name), its name, \
                or an absolute folder for exactly that directory (repeatable)"
    )]
    #[serde(
        deserialize_with = "crate::search_filter::one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub project: Vec<String>,
    /// Literal substring, ASCII case insensitive; no wildcard syntax. Omit when unused;
    /// supplied text must be nonempty, at most 4096 bytes, without control characters.
    #[schemars(length(min = 1, max = 4096))]
    #[arg(long)]
    pub title_contains: Option<String>,
    /// Identifier kind; supply together with `reference_key`.
    #[arg(long, value_enum, requires = "reference_key")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_kind: Option<mash_model::references::Kind>,
    /// GitHub owner/repo#number or URL; commit prefix (7–40 hex); or a whole file path suffix.
    #[arg(long, requires = "reference_kind")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_key: Option<String>,
    /// Inclusive thread activity cutoff in Unix seconds.
    #[arg(
        long,
        value_parser = cutoff,
        help = "Only chats active since this time: a date (2026-11-20), a timestamp, \
                an age such as 3d or 12h, or Unix seconds"
    )]
    pub after: Option<i64>,
    /// Exclusive thread activity cutoff in Unix seconds.
    #[arg(
        long,
        value_parser = cutoff,
        help = "Only chats last active before this time, written as for --after"
    )]
    pub before: Option<i64>,
    #[arg(long, value_enum, default_value = "updated-at")]
    pub sort: Sort,
    #[arg(long, value_enum, default_value = "desc")]
    pub direction: Direction,
    /// Results per page, from 1 to 100; use `next_offset` to fetch another page.
    #[schemars(range(min = 1, max = 100))]
    #[arg(long, default_value_t = 50)]
    pub limit: usize,
    /// Page offset, from 0 to 10000.
    #[schemars(range(min = 0, max = 10000))]
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
    /// Leave out chats an agent marked as subagents it started for its own
    /// subtasks, so a list shows the chats people had.
    #[arg(long)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub exclude_subagents: bool,
    /// Exclude the caller's machine from the results.
    #[arg(skip)]
    pub exclude_self: bool,
}

/// A command-line time for `--after` and `--before`, in Unix seconds: a date
/// or RFC3339 timestamp, an age back from now (`90m`, `12h`, `3d`, `2w`), or
/// Unix seconds as the MCP tool takes them.
fn cutoff(value: &str) -> Result<i64, String> {
    if let Ok(seconds) = value.parse::<i64>() {
        return Ok(seconds);
    }
    if let Some(age) = age_seconds(value) {
        let now = jiff::Timestamp::now().as_second();
        return Ok(now.saturating_sub(age));
    }
    crate::search_filter::timestamp(value).map_err(|_| {
        "use a date (2026-11-20), an RFC3339 timestamp, an age such as 3d or 12h, or Unix seconds"
            .to_owned()
    })
}

/// `3d` and the like as seconds; None for anything else.
fn age_seconds(value: &str) -> Option<i64> {
    let unit = value.chars().last()?;
    let count: i64 = value[..value.len() - unit.len_utf8()].parse().ok()?;
    let seconds = match unit {
        'm' => 60,
        'h' => 3_600,
        'd' => 86_400,
        'w' => 604_800,
        _ => return None,
    };
    (count >= 0).then(|| count.saturating_mul(seconds))
}

impl Default for Request {
    fn default() -> Self {
        Self {
            agents: None,
            provider: Vec::new(),
            exporter: Vec::new(),
            node: Vec::new(),
            project: Vec::new(),
            title_contains: None,
            reference_kind: None,
            reference_key: None,
            exclude_subagents: false,
            after: None,
            before: None,
            sort: Sort::default(),
            direction: Direction::default(),
            limit: 50,
            offset: 0,
            exclude_self: false,
        }
    }
}

impl Request {
    pub fn reference(&self) -> Result<Option<mash_model::references::Filter>, AppError> {
        match (self.reference_kind, self.reference_key.as_deref()) {
            (Some(kind), Some(key)) => mash_model::references::Filter::new(kind, key).map(Some),
            (None, None) => Ok(None),
            _ => Err(AppError::usage(
                "supply reference_kind and reference_key together",
            )),
        }
    }

    pub fn validate(&self) -> Result<(), AppError> {
        self.reference()?;
        if let Some(agents) = &self.agents {
            agents.validate()?;
        }
        if !(1..=100).contains(&self.limit) || self.offset > 10_000 {
            return Err(AppError::usage(
                "chat pages require limit 1–100 and offset 0–10000",
            ));
        }
        crate::search_filter::Filter::Provider(self.provider.clone()).validate()?;
        crate::search_filter::Filter::Exporter(self.exporter.clone()).validate()?;
        crate::search_filter::Filter::Node(self.node.clone()).validate()?;
        crate::search_filter::Filter::Project(self.project.clone()).validate()?;
        if let Some(title) = &self.title_contains
            && (title.trim().is_empty()
                || title.len() > 4096
                || title.chars().any(char::is_control))
        {
            return Err(AppError::usage(
                "chat title filters require nonempty text of at most 4096 bytes without control characters",
            ));
        }
        for timestamp in [self.after, self.before].into_iter().flatten() {
            crate::search_filter::Filter::After(timestamp).validate()?;
        }
        Ok(())
    }

    pub fn admits_node(&self, node: &str, caller: &str) -> bool {
        !(self.exclude_self && node == caller)
            && (self.node.is_empty() || self.node.iter().any(|value| value == node))
    }

    /// Metadata filters. The service applies project aliases and reference
    /// matches before a chat is collected.
    fn matches(&self, thread: &Chat) -> bool {
        (self.provider.is_empty() || self.provider.contains(&thread.provider))
            && self
                .agents
                .as_ref()
                .is_none_or(|agents| agents.matches(thread.provider, &thread.chat_id))
            && (self.exporter.is_empty()
                || thread
                    .provider
                    .exporter(&thread.chat_id)
                    .is_some_and(|name| self.exporter.iter().any(|wanted| wanted == name)))
            && !(self.exclude_subagents && thread.metadata.subagent.is_some())
            && self.title_contains.as_ref().is_none_or(|title| {
                thread.metadata.title.as_ref().is_some_and(|value| {
                    value
                        .to_ascii_lowercase()
                        .contains(&title.to_ascii_lowercase())
                })
            })
            && self.after.is_none_or(|after| {
                thread
                    .metadata
                    .updated_at
                    .is_some_and(|time| time >= after * 1000)
            })
            && self.before.is_none_or(|before| {
                thread
                    .metadata
                    .updated_at
                    .is_some_and(|time| time < before * 1000)
            })
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::struct_field_names,
    reason = "chat_id is the public identity field shared with search results"
)]
pub struct Chat {
    pub chat_id: String,
    pub provider: crate::provider::Provider,
    pub node_id: String,
    #[serde(flatten)]
    pub metadata: ChatMetadata,
    /// The chat's first message by display position, which `view` accepts.
    /// None when the chat has no retained messages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_message_id: Option<String>,
    /// How many indexed chats the agent marked as subagents this chat started.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub subagents: u32,
    /// The identifiers and evidence that matched the requested reference filter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<mash_model::references::Reference>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// Cuts a title to the line a chat list shows, before secrets are masked.
///
/// A title is often the chat's entire first prompt. Lists show at most the
/// first 240 characters of its first non-empty line, so masking the rest is
/// wasted work. Every masking pattern that can hide text on that line matches
/// within the line, and the 4096-character cap leaves a secret that starts in
/// the shown part far more room than any pattern needs to recognise it.
pub fn headline(title: &mut String) {
    let Some(line) = title.lines().find(|line| !line.trim().is_empty()) else {
        return;
    };
    let end = line
        .char_indices()
        .nth(4096)
        .map_or(line.len(), |(at, _)| at);
    if end != title.len() {
        *title = line[..end].to_owned();
    }
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ChatCatalogPage")]
pub struct Page {
    pub chats: Vec<Chat>,
    pub next_offset: Option<usize>,
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
enum Value {
    Time(i64),
    Title(String),
}

#[derive(Clone, Eq, PartialEq)]
struct Key {
    value: Option<Value>,
    descending: bool,
    provider: crate::provider::Provider,
    id: String,
    node: String,
}

impl Ord for Key {
    fn cmp(&self, other: &Self) -> Ordering {
        let direction = self.descending.cmp(&other.descending);
        if direction != Ordering::Equal {
            return direction;
        }
        let value = match (&self.value, &other.value) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(left), Some(right)) => {
                let order = left.cmp(right);
                if self.descending {
                    order.reverse()
                } else {
                    order
                }
            }
        };
        value
            .then_with(|| self.provider.to_string().cmp(&other.provider.to_string()))
            .then_with(|| self.id.cmp(&other.id))
            .then_with(|| self.node.cmp(&other.node))
    }
}
impl PartialOrd for Key {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Retain only a bounded page window; duplicate copies choose their best sort key.
pub struct Collector {
    request: Request,
    rows: BTreeMap<Key, Chat>,
    identities: HashMap<(crate::provider::Provider, String), Key>,
}

impl Collector {
    pub fn new(request: Request) -> Result<Self, AppError> {
        request.validate()?;
        Ok(Self {
            request,
            rows: BTreeMap::new(),
            identities: HashMap::new(),
        })
    }

    pub fn push(&mut self, thread: Chat) {
        if !self.request.matches(&thread) {
            return;
        }
        let value = match self.request.sort {
            Sort::UpdatedAt => thread.metadata.updated_at.map(Value::Time),
            Sort::CreatedAt => thread.metadata.created_at.map(Value::Time),
            Sort::Title => thread.metadata.title.clone().map(Value::Title),
        };
        let key = Key {
            value,
            descending: matches!(self.request.direction, Direction::Desc),
            provider: thread.provider,
            id: thread.chat_id.clone(),
            node: thread.node_id.clone(),
        };
        let identity = (thread.provider, thread.chat_id.clone());
        if let Some(previous) = self.identities.get(&identity) {
            if key >= *previous {
                return;
            }
            self.rows.remove(previous);
        }
        self.identities.insert(identity, key.clone());
        self.rows.insert(key, thread);
        if self.rows.len() > self.request.offset + self.request.limit + 1 {
            let (_, removed) = self
                .rows
                .pop_last()
                .expect("window contains at least one row");
            self.identities.remove(&(removed.provider, removed.chat_id));
        }
    }

    pub fn finish(self) -> Page {
        let next_offset = (self.rows.len() > self.request.offset + self.request.limit
            && self.request.offset + self.request.limit <= 10_000)
            .then_some(self.request.offset + self.request.limit);
        Page {
            chats: self
                .rows
                .into_values()
                .skip(self.request.offset)
                .take(self.request.limit)
                .collect(),
            next_offset,
        }
    }
}

//! View query models: selection and boolean predicates over silver metadata.
use crate::provider::Provider;
use rmcp::schemars;
use serde::{Deserialize, Serialize};

use crate::AppError;

mod sql;

/// The order of results that qualify as evidence.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Deserialize,
    Serialize,
    clap::ValueEnum,
    schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    /// Most relevant first, with newer messages favoured among comparable ones.
    #[default]
    Relevance,
    /// Newest first within the returned page; a chat sorts by its latest matching message.
    Recent,
}

/// A list selector also takes one value on its own. Small models often write
/// `"project": "/path"` where the schema says a list; the meaning is plain.
pub fn one_or_many<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given<T> {
        Many(Vec<T>),
        One(T),
    }
    Ok(match Given::deserialize(deserializer)? {
        Given::Many(values) => values,
        Given::One(value) => vec![value],
    })
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    /// flexible (default) enables prefix and typo matching; strict preserves literals.
    pub match_mode: crate::views::matching::Mode,
    /// relevance (default) or recent: newest first within each page of relevant results.
    pub sort: Sort,
    /// Provider alternatives; omitted or empty selects all providers.
    #[serde(deserialize_with = "one_or_many")]
    pub provider: Vec<Provider>,
    /// Only messages from the last this many days.
    pub days: Option<u32>,
    /// Machines to search; omitted or empty selects all.
    #[serde(deserialize_with = "one_or_many")]
    pub node: Vec<String>,
    /// Who wrote the message, such as user or assistant; omitted or empty selects all.
    #[serde(deserialize_with = "one_or_many")]
    pub role: Vec<crate::role::Role>,
    /// Canonical chat IDs from search or `list_chats`; omitted or empty selects all chats.
    #[serde(rename = "chat")]
    #[serde(deserialize_with = "one_or_many")]
    pub chat: Vec<String>,
    /// A project, by its repository address in any spelling
    /// (`github.com/owner/name` or `owner/name`), its name, or `machine:/folder`
    /// for one without a repository: its chats under every address and folder
    /// it is known by. An absolute folder selects chats recorded in exactly that
    /// working directory. Repeat for alternatives.
    #[serde(deserialize_with = "one_or_many")]
    pub project: Vec<String>,
    /// Exact Git origin URL; repeat for alternatives.
    #[serde(deserialize_with = "one_or_many")]
    pub repository: Vec<String>,
    /// Inclusive Unix timestamp in seconds.
    pub after: Option<i64>,
    /// Exclusive Unix timestamp in seconds.
    pub before: Option<i64>,
    /// Boolean expression using all/any/not and metadata predicates. Accepted
    /// but not listed in the tool's schema: it repeats the plain selectors,
    /// and a schema that refers to itself is refused by some model services.
    #[schemars(skip)]
    pub filter: Option<Filter>,
    /// Also search chats an agent started as subagents for its own subtasks.
    /// They are left out unless this is set; chats named in `chat` are always
    /// searched.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub include_subagents: bool,
}

/// Whether a search's results may come from subagent chats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subagents {
    Excluded,
    Included,
}

impl Subagents {
    /// The hits a search may return. Applied before anything is ranked or
    /// paged, so a page left without subagent chats is still a full page.
    ///
    /// Hits from the shared index carry the marker their machine published,
    /// so other machines' subagents leave too. A chat that machine has not
    /// published with its marker yet carries none and stays.
    pub fn admit(self, mut hits: Vec<crate::storage::SearchHit>) -> Vec<crate::storage::SearchHit> {
        if self == Self::Excluded {
            hits.retain(|hit| hit.metadata.subagent.is_none());
        }
        hits
    }
}

#[derive(Clone)]
pub struct Scope {
    pub match_mode: crate::views::matching::Mode,
    pub filter: Filter,
    pub node: String,
    pub subagents: Subagents,
}

/// Predicate names only; diagnostics never echo filter values or the query.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Field {
    Provider,
    Node,
    Role,
    Chat,
    Project,
    Repository,
    After,
    Before,
}

impl Selection {
    pub fn fields(&self) -> Vec<Field> {
        let mut fields = std::collections::BTreeSet::new();
        for (present, field) in [
            (!self.provider.is_empty(), Field::Provider),
            (!self.node.is_empty(), Field::Node),
            (!self.role.is_empty(), Field::Role),
            (!self.chat.is_empty(), Field::Chat),
            (!self.project.is_empty(), Field::Project),
            (!self.repository.is_empty(), Field::Repository),
            (self.after.is_some() || self.days.is_some(), Field::After),
            (self.before.is_some(), Field::Before),
        ] {
            if present {
                fields.insert(field);
            }
        }
        if let Some(filter) = &self.filter {
            filter.fields(&mut fields);
        }
        fields.into_iter().collect()
    }

    pub fn resolve(self, node: &str) -> Result<Scope, AppError> {
        // A search that names its chats searches them, subagents or not.
        let subagents = if self.include_subagents || self.fields().contains(&Field::Chat) {
            Subagents::Included
        } else {
            Subagents::Excluded
        };
        let mut all = Vec::new();
        if !self.provider.is_empty() {
            all.push(Filter::Provider(self.provider));
        }
        if !self.role.is_empty() {
            all.push(Filter::Role(self.role));
        }
        // An absolute folder is a working directory; anything else names a
        // project, which the service resolves through the group's aliases.
        let (folders, projects): (Vec<String>, Vec<String>) = self
            .project
            .into_iter()
            .partition(|value| mash_model::project::folder(value).is_some());
        let project = match (folders.is_empty(), projects.is_empty()) {
            (_, true) => folders,
            (true, false) => {
                all.push(Filter::InProject(projects));
                Vec::new()
            }
            (false, false) => {
                all.push(Filter::Any(vec![
                    Filter::Project(folders),
                    Filter::InProject(projects),
                ]));
                Vec::new()
            }
        };
        for (values, constructor) in [
            (self.node, Filter::Node as fn(Vec<String>) -> Filter),
            (self.chat, Filter::Chat),
            (project, Filter::Project),
            (self.repository, Filter::Repository),
        ] {
            if !values.is_empty() {
                all.push(constructor(values));
            }
        }
        if let Some(days) = self.days {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| AppError::usage("invalid system clock"))?
                .as_secs();
            let cutoff = now.saturating_sub(u64::from(days) * 86400);
            all.push(Filter::After(
                i64::try_from(cutoff).map_err(|_| AppError::usage("invalid system clock"))?,
            ));
        }
        if let Some(after) = self.after {
            all.push(Filter::After(after));
        }
        if let Some(before) = self.before {
            all.push(Filter::Before(before));
        }
        if let Some(filter) = self.filter {
            all.push(filter);
        }
        let filter = Filter::All(all);
        filter.validate()?;
        Ok(Scope {
            match_mode: self.match_mode,
            filter,
            node: node.to_owned(),
            subagents,
        })
    }
}

/// Values within one field are alternatives. Compose fields with all, any, and not.
#[derive(Debug, Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
    Node(Vec<String>),
    Provider(Vec<Provider>),
    Role(Vec<crate::role::Role>),
    Chat(Vec<String>),
    Project(Vec<String>),
    Repository(Vec<String>),
    /// Inclusive Unix timestamp in seconds.
    After(i64),
    /// Exclusive Unix timestamp in seconds.
    Before(i64),
    /// Chats of a project, named by its address, `machine:/folder` or name.
    /// The service replaces it with the addresses and folders the project is
    /// known by before searching; unresolved, it matches nothing.
    InProject(Vec<String>),
}

impl Filter {
    fn fields(&self, fields: &mut std::collections::BTreeSet<Field>) {
        let field = match self {
            Self::All(children) | Self::Any(children) => {
                for child in children {
                    child.fields(fields);
                }
                return;
            }
            Self::Not(child) => return child.fields(fields),
            Self::Node(_) => Field::Node,
            Self::Provider(_) => Field::Provider,
            Self::Role(_) => Field::Role,
            Self::Chat(_) => Field::Chat,
            Self::Project(_) | Self::InProject(_) => Field::Project,
            Self::Repository(_) => Field::Repository,
            Self::After(_) => Field::After,
            Self::Before(_) => Field::Before,
        };
        fields.insert(field);
    }

    pub fn validate(&self) -> Result<(), AppError> {
        self.validate_at(0, &mut 0)
    }

    fn validate_at(&self, depth: usize, count: &mut usize) -> Result<(), AppError> {
        *count += 1;
        if depth > 8 || *count > 128 {
            return Err(AppError::usage(
                "search filter exceeds depth 8 or 128 expressions",
            ));
        }
        match self {
            Self::All(children) | Self::Any(children) => {
                for child in children {
                    child.validate_at(depth + 1, count)?;
                }
            }
            Self::Not(child) => child.validate_at(depth + 1, count)?,
            Self::After(time) | Self::Before(time) => {
                if !(0..=253_402_300_799).contains(time) {
                    return Err(AppError::usage(
                        "filter timestamps must be between 1970 and 9999",
                    ));
                }
            }
            _ => {
                let values = self.values();
                if values.len() > 100
                    || values.iter().any(|s| {
                        s.trim().is_empty() || s.len() > 4096 || s.chars().any(char::is_control)
                    })
                {
                    return Err(AppError::usage(
                        "filter lists accept up to 100 nonempty values of at most 4096 bytes",
                    ));
                }
            }
        }
        Ok(())
    }

    /// Whether some message from `node` could match. Only node predicates
    /// are decided here; any other predicate might hold for some message, so
    /// `false` means the filter rules the node out whatever its messages say.
    pub fn admits_node(&self, node: &str) -> bool {
        self.on_node(node) != Some(false)
    }

    /// The filter's value for every message of `node`, when node predicates
    /// alone settle it. Empty lists and an empty `any` match nothing, as in
    /// the compiled SQL and Qdrant conditions.
    fn on_node(&self, node: &str) -> Option<bool> {
        match self {
            Self::All(children) => {
                let values: Vec<_> = children.iter().map(|child| child.on_node(node)).collect();
                if values.contains(&Some(false)) {
                    Some(false)
                } else {
                    values
                        .iter()
                        .all(|value| *value == Some(true))
                        .then_some(true)
                }
            }
            Self::Any(children) => {
                let values: Vec<_> = children.iter().map(|child| child.on_node(node)).collect();
                if values.contains(&Some(true)) {
                    Some(true)
                } else {
                    values
                        .iter()
                        .all(|value| *value == Some(false))
                        .then_some(false)
                }
            }
            Self::Not(child) => child.on_node(node).map(|value| !value),
            Self::Node(nodes) => Some(nodes.iter().any(|candidate| candidate == node)),
            _ => None,
        }
    }

    fn values(&self) -> Vec<&str> {
        match self {
            Self::Node(v)
            | Self::Chat(v)
            | Self::Project(v)
            | Self::Repository(v)
            | Self::InProject(v) => v.iter().map(String::as_str).collect(),
            Self::Provider(v) => v.iter().map(|p| p.as_str()).collect(),
            Self::Role(v) => v.iter().map(crate::role::Role::as_str).collect(),
            _ => Vec::new(),
        }
    }
}

pub fn timestamp(value: &str) -> Result<i64, AppError> {
    let time = value
        .parse::<jiff::Timestamp>()
        .or_else(|_| {
            jiff::civil::Date::strptime("%Y-%m-%d", value)
                .and_then(|date| date.to_zoned_datetime(jiff::tz::TimeZone::UTC))
                .map(|midnight| midnight.timestamp())
        })
        .map(jiff::Timestamp::as_second)
        .map_err(|_| AppError::usage("dates must be YYYY-MM-DD or RFC3339 timestamps"))?;
    Filter::After(time).validate()?;
    Ok(time)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_fields_are_deduplicated_across_boolean_and_shorthand_filters() {
        let selection: Selection = serde_json::from_str(
            r#"{
            "provider":["codex"], "days":0,
            "filter":{"all":[{"provider":[]},{"any":[{"role":["user"]},
                {"not":{"project":["private-filter-canary"]}}]},{"after":1}]}
        }"#,
        )
        .unwrap();
        assert_eq!(
            selection.fields(),
            [Field::Provider, Field::Role, Field::Project, Field::After]
        );
        assert!(
            !serde_json::to_string(&selection.fields())
                .unwrap()
                .contains("private-filter-canary")
        );
        assert_eq!(Selection::default().fields(), [] as [Field; 0]);
    }

    #[test]
    fn expressions_validate_and_compile_without_interpolating_query_syntax() {
        let f: Filter = serde_json::from_str(r#"{"all":[{"any":[{"provider":["codex"]},{"role":["user"]}]},{"not":{"project":["x') OR TRUE --"]}},{"after":1}]}"#).unwrap();
        f.validate().unwrap();
        assert!(f.sql(Some("local")).contains("'x'') OR TRUE --'"));
        assert_eq!(
            Filter::Node(vec!["local".into()]).sql(Some("local")),
            "COALESCE('local' IN ('local'), FALSE)"
        );
        assert_eq!(timestamp("2026-09-30").unwrap(), 1_790_726_400);
        // A timestamp keeps its own offset; a bare date is midnight UTC.
        assert_eq!(timestamp("2026-09-30T00:00:00Z").unwrap(), 1_790_726_400);
        assert_eq!(
            timestamp("2026-09-30T02:00:00.75+02:00").unwrap(),
            1_790_726_400
        );
        assert!(timestamp("2026-09-30T00:00:00").is_err());
        assert!(timestamp("yesterday").is_err());
        assert!(serde_json::from_str::<Filter>(r#"{"provider":["invalid"]}"#).is_err());
        assert!(Filter::Project(vec!["nul\0".into()]).validate().is_err());
        let mut deep = Filter::All(vec![]);
        for _ in 0..10 {
            deep = Filter::Not(Box::new(deep));
        }
        assert!(deep.validate().is_err());
        assert!(serde_json::from_str::<Filter>(r#"{"project":["x"],"role":["user"]}"#).is_err());
    }

    #[test]
    fn only_node_predicates_rule_a_node_out() {
        let filter = |json: &str| serde_json::from_str::<Filter>(json).unwrap();
        let only_a = filter(r#"{"node":["a"]}"#);
        assert!(only_a.admits_node("a"));
        assert!(!only_a.admits_node("b"));
        assert!(!filter(r#"{"node":[]}"#).admits_node("a"));
        assert!(!filter(r#"{"not":{"node":["a"]}}"#).admits_node("a"));
        assert!(filter(r#"{"not":{"node":["a"]}}"#).admits_node("b"));
        // Another predicate might hold for some of b's messages.
        let either = filter(r#"{"any":[{"node":["a"]},{"project":["p"]}]}"#);
        assert!(either.admits_node("b"));
        assert!(!filter(r#"{"all":[{"node":["a"]},{"project":["p"]}]}"#).admits_node("b"));
        assert!(filter(r#"{"not":{"all":[{"node":["a"]},{"role":["user"]}]}}"#).admits_node("a"));
        assert!(!filter(r#"{"any":[]}"#).admits_node("a"));
        assert!(filter(r#"{"all":[]}"#).admits_node("a"));
        assert!(filter(r#"{"provider":["codex"]}"#).admits_node("a"));
        let resolved = Selection {
            node: vec!["a".into()],
            ..Selection::default()
        }
        .resolve("caller")
        .unwrap();
        assert!(!resolved.filter.admits_node("b"));
    }

    #[test]
    fn a_list_selector_takes_one_value_or_several() {
        let one: Selection =
            serde_json::from_str(r#"{"project": "/work/app", "provider": "codex"}"#).unwrap();
        assert_eq!(one.project, ["/work/app"]);
        assert_eq!(one.provider.len(), 1);
        let many: Selection =
            serde_json::from_str(r#"{"project": ["/work/app", "/work/site"], "chat": []}"#)
                .unwrap();
        assert_eq!(many.project.len(), 2);
        assert!(many.chat.is_empty() && many.node.is_empty());
        assert!(serde_json::from_str::<Selection>(r#"{"project": 7}"#).is_err());
    }
}

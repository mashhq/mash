//! Strict TOML input models and semantic validation, without filesystem I/O.
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    DEFAULT_PARALLEL_READS, DEFAULT_SINCE_DAYS, MAX_PARALLEL_READS, MAX_SINCE_DAYS, SharedConfig,
};
use crate::AppError;
use crate::config::Agent;
use crate::provider::{Provider, ProviderRoots};

#[derive(Debug)]
pub(super) struct ParsedDocument {
    pub(super) analytics: super::Analytics,
    pub(super) embeddings: super::Embeddings,
    pub(super) reranking: super::Reranking,
    pub(super) assistant: Option<super::Assistant>,
    pub(super) decisions: Option<super::Decisions>,
    pub(super) qdrant: super::QdrantConfig,
    pub(super) attachments: crate::attachments::Configuration,
    pub(super) redaction: crate::redaction::Settings,
    pub(super) records: crate::records::capture::Policy,
    pub(super) providers: ProviderRoots,
    pub(super) since_days: Option<u32>,
    pub(super) parallel_reads: usize,
    pub(super) shared: Option<SharedConfig>,
    pub(super) views: crate::views::config::Configuration,
    pub(super) connected_agents: Vec<Agent>,
    pub(super) usage: super::Usage,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawDocument {
    #[serde(default)]
    analytics: super::Analytics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agents: Option<RawAgents>,
    #[serde(default)]
    embeddings: super::Embeddings,
    #[serde(default)]
    reranking: super::Reranking,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assistant: Option<super::Assistant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    decisions: Option<super::Decisions>,
    #[serde(default)]
    records: crate::records::capture::Policy,
    #[serde(default)]
    qdrant: super::QdrantConfig,
    #[serde(default)]
    attachments: crate::attachments::Configuration,
    version: u32,
    providers: RawProviders,
    #[serde(default)]
    index: RawIndex,
    #[serde(rename = "server")]
    shared: Option<SharedConfig>,
    #[serde(default)]
    views: crate::views::config::Configuration,
    #[serde(default)]
    redaction: crate::redaction::Settings,
    #[serde(default, skip_serializing_if = "super::Usage::is_default")]
    usage: super::Usage,
}

type RawProviders = BTreeMap<Provider, RawProvider>;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawProvider {
    roots: Vec<PathBuf>,
}

/// The agents `mash init` registered Mash with.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawAgents {
    connected: Vec<Agent>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawIndex {
    since_days: Option<u32>,
    #[serde(default)]
    all_history: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parallel_reads: Option<u32>,
}

/// Change only the settings offered by setup, preserving all other typed fields.
pub(super) fn configure(text: &str, choices: &super::init::Choices) -> Result<String, AppError> {
    parse_document(text.as_bytes())?;
    let mut document: RawDocument = toml::from_str(text)
        .map_err(|error| AppError::configuration(format!("invalid configuration: {error}")))?;
    document.providers = choices
        .providers
        .iter()
        .map(|(provider, roots)| {
            (
                *provider,
                RawProvider {
                    roots: roots.clone(),
                },
            )
        })
        .collect();
    document.index.since_days = choices.since_days;
    document.index.all_history = choices.since_days.is_none();
    document.shared.clone_from(&choices.shared);
    document.records.clone_from(&choices.records);
    let text = toml::to_string_pretty(&document)
        .map_err(|error| AppError::configuration(format!("serialize configuration: {error}")))?;
    parse_document(text.as_bytes())?;
    Ok(text)
}

/// What the dashboard's settings page may change; see [`super::settings`].
pub(super) struct Edit<'a> {
    pub(super) providers: &'a ProviderRoots,
    pub(super) since_days: Option<u32>,
    pub(super) memory_capture: bool,
    pub(super) redaction: crate::redaction::Settings,
    /// The assistant's offered fields, when the request says. Its service
    /// and key are never set here.
    pub(super) assistant: Option<AssistantEdit<'a>>,
    /// Insights' home time zone; `None` leaves it to this machine's zone.
    pub(super) time_zone: Option<&'a str>,
}

/// Whether the assistant is on, which model it uses, which model writes
/// Your month (`None`, its own), and whether the service on this computer
/// annotates with it.
pub(super) struct AssistantEdit<'a> {
    pub(super) enabled: bool,
    pub(super) model: &'a str,
    pub(super) reflection_model: Option<&'a str>,
    /// `None` keeps it as it is.
    pub(super) annotate: Option<bool>,
    pub(super) background: BackgroundEdit,
}

/// What a change does to background annotation.
#[derive(Clone, Copy)]
pub(super) enum BackgroundEdit {
    /// Keep it as it is.
    Keep,
    /// Turn it off, or on with these limits.
    Set(Option<super::Background>),
}

/// Apply `edit` to the file's text, preserving every other typed field. The
/// result is validated as a whole before it is returned.
pub(super) fn edit(text: &str, edit: &Edit) -> Result<String, AppError> {
    parse_document(text.as_bytes())?;
    let mut document: RawDocument = toml::from_str(text)
        .map_err(|error| AppError::configuration(format!("invalid configuration: {error}")))?;
    document.providers = edit
        .providers
        .iter()
        .map(|(provider, roots)| {
            (
                *provider,
                RawProvider {
                    roots: roots.clone(),
                },
            )
        })
        .collect();
    document.index.since_days = edit.since_days;
    document.index.all_history = edit.since_days.is_none();
    document.records.enabled = edit.memory_capture;
    document.redaction = edit.redaction;
    document.analytics.time_zone = edit.time_zone.map(str::to_owned);
    if let Some(change) = &edit.assistant {
        let assistant = document.assistant.as_mut().ok_or_else(|| {
            AppError::configuration(
                "no assistant is configured; add an [assistant] table to the configuration file first",
            )
        })?;
        assistant.enabled = change.enabled;
        change.model.clone_into(&mut assistant.model);
        assistant.reflection_model = change.reflection_model.map(str::to_owned);
        if let Some(annotate) = change.annotate {
            assistant.annotate = annotate;
        }
        if let BackgroundEdit::Set(background) = change.background {
            assistant.background = background;
        }
        // Background annotation is a kind of annotation: off with it.
        if !assistant.annotate {
            assistant.background = None;
        }
    }
    let text = toml::to_string_pretty(&document)
        .map_err(|error| AppError::configuration(format!("serialize configuration: {error}")))?;
    parse_document(text.as_bytes())?;
    Ok(text)
}

/// Name `shared` as the service, preserving every other typed field,
/// whichever histories the configuration names, none included.
pub(super) fn with_shared(text: &str, shared: super::SharedConfig) -> Result<String, AppError> {
    parse_document(text.as_bytes())?;
    let mut document: RawDocument = toml::from_str(text)
        .map_err(|error| AppError::configuration(format!("invalid configuration: {error}")))?;
    document.shared = Some(shared);
    let text = toml::to_string_pretty(&document)
        .map_err(|error| AppError::configuration(format!("serialize configuration: {error}")))?;
    parse_document(text.as_bytes())?;
    Ok(text)
}

/// Replace the assistant's table with `assistant`, preserving every other
/// typed field, as the dashboard does when someone sets Mashy up there.
pub(super) fn with_assistant(text: &str, assistant: super::Assistant) -> Result<String, AppError> {
    parse_document(text.as_bytes())?;
    let mut document: RawDocument = toml::from_str(text)
        .map_err(|error| AppError::configuration(format!("invalid configuration: {error}")))?;
    document.assistant = Some(assistant);
    let text = toml::to_string_pretty(&document)
        .map_err(|error| AppError::configuration(format!("serialize configuration: {error}")))?;
    parse_document(text.as_bytes())?;
    Ok(text)
}

/// Each table's own rules, before the rules that span tables.
fn validate_tables(raw: &RawDocument) -> Result<(), AppError> {
    raw.analytics.validate()?;
    raw.qdrant.validate()?;
    raw.embeddings.validate()?;
    raw.reranking.validate()?;
    raw.assistant
        .as_ref()
        .map_or(Ok(()), super::Assistant::validate)?;
    raw.decisions
        .as_ref()
        .map_or(Ok(()), super::Decisions::validate)?;
    raw.views.validate()?;
    raw.usage.validate()?;
    raw.attachments.validate()
}

pub(super) fn parse_document(bytes: &[u8]) -> Result<ParsedDocument, AppError> {
    let contents = std::str::from_utf8(bytes)
        .map_err(|_| AppError::configuration("configuration must be UTF-8 TOML"))?;
    let raw: RawDocument = toml::from_str(contents).map_err(|error: toml::de::Error| {
        // A setting this version does not know is most often one an earlier
        // version wrote, so say how to bring the file up to date.
        let retired = if error.message().contains("unknown field") {
            " If an earlier Mash wrote this file, remove that setting (https://getmash.io/upgrades/#settings-that-are-no-longer-accepted lists them), or run `mash init --force` to write a new configuration and keep this one as config.toml.previous."
        } else {
            ""
        };
        AppError::configuration(format!(
            "invalid configuration TOML: {}{retired}",
            error.message()
        ))
    })?;
    if raw.records.backfill_since.is_some_and(|time| time < 0) {
        return Err(AppError::configuration(
            "records backfill_since must be a nonnegative Unix timestamp in milliseconds",
        ));
    }
    if raw.version != 1 {
        return Err(AppError::configuration(format!(
            "unsupported configuration version: {}",
            raw.version
        )));
    }
    validate_tables(&raw)?;
    let (since_days, parallel_reads) = index(&raw.index)?;
    if let Some(shared) = &raw.shared {
        validate_identifier(&shared.group_id, "group ID")?;
        validate_identifier(&shared.node_id, "node ID")?;
        let name = &shared.token_env;
        if name.is_empty()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || name.as_bytes()[0].is_ascii_digit()
        {
            return Err(AppError::configuration("invalid token_env"));
        }
        let url = reqwest::Url::parse(&shared.api_url)
            .map_err(|_| AppError::configuration("invalid server api_url"))?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host_str().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(AppError::configuration(
                "server api_url must be HTTP(S), without credentials, query, or fragment",
            ));
        }
    }
    let connected_agents = raw.agents.map_or_else(Vec::new, |agents| agents.connected);
    if connected_agents
        .iter()
        .enumerate()
        .any(|(index, agent)| connected_agents[..index].contains(agent))
    {
        return Err(AppError::configuration(
            "agents connected must not repeat an agent",
        ));
    }
    Ok(ParsedDocument {
        analytics: raw.analytics,
        embeddings: raw.embeddings,
        reranking: raw.reranking,
        assistant: raw.assistant,
        decisions: raw.decisions,
        qdrant: raw.qdrant,
        attachments: raw.attachments,
        redaction: raw.redaction,
        records: raw.records,
        providers: raw
            .providers
            .into_iter()
            .map(|(provider, roots)| validate_roots(roots, provider).map(|roots| (provider, roots)))
            .collect::<Result<_, _>>()?,
        since_days,
        parallel_reads,
        shared: raw.shared,
        views: raw.views,
        connected_agents,
        usage: raw.usage,
    })
}

/// `[index]`: how far back history is read, and how many sources at once.
fn index(index: &RawIndex) -> Result<(Option<u32>, usize), AppError> {
    if index.all_history && index.since_days.is_some() {
        return Err(AppError::configuration(
            "index all_history and since_days cannot both be specified",
        ));
    }
    let since_days = if index.all_history {
        None
    } else {
        Some(index.since_days.unwrap_or(DEFAULT_SINCE_DAYS))
    };
    if since_days.is_some_and(|days| !(1..=MAX_SINCE_DAYS).contains(&days)) {
        return Err(AppError::configuration(
            "index since_days must be between 1 and 36500",
        ));
    }
    let parallel_reads = match index.parallel_reads {
        None => DEFAULT_PARALLEL_READS,
        Some(reads @ 1..=MAX_PARALLEL_READS) => {
            usize::try_from(reads).unwrap_or(DEFAULT_PARALLEL_READS)
        }
        Some(_) => {
            return Err(AppError::configuration(
                "index parallel_reads must be between 1 and 16",
            ));
        }
    };
    Ok((since_days, parallel_reads))
}

/// Add `agents` to the recorded `[agents] connected` list, or `None` when
/// every one is already recorded. A file without the table gets it appended,
/// so its comments and layout are kept.
pub(super) fn connect_agents(text: &str, agents: &[Agent]) -> Result<Option<String>, AppError> {
    let parsed = parse_document(text.as_bytes())?;
    let mut added = Vec::new();
    for &agent in agents {
        if !parsed.connected_agents.contains(&agent) && !added.contains(&agent) {
            added.push(agent);
        }
    }
    if added.is_empty() {
        return Ok(None);
    }
    let mut document: RawDocument = toml::from_str(text)
        .map_err(|error| AppError::configuration(format!("invalid configuration: {error}")))?;
    let updated = if let Some(recorded) = &mut document.agents {
        recorded.connected.extend(added);
        toml::to_string_pretty(&document)
            .map_err(|error| AppError::configuration(format!("serialize configuration: {error}")))?
    } else {
        let table = toml::to_string(&RawDocumentAgents {
            agents: RawAgents { connected: added },
        })
        .map_err(|error| AppError::configuration(format!("serialize configuration: {error}")))?;
        let separator = if text.ends_with('\n') || text.is_empty() {
            ""
        } else {
            "\n"
        };
        format!(
            "{text}{separator}\n# Agents `mash init` registered Mash with; `mash status --installation`\n# reports them as needing repair if their registration goes missing.\n{table}"
        )
    };
    parse_document(updated.as_bytes())?;
    Ok(Some(updated))
}

#[derive(Serialize)]
struct RawDocumentAgents {
    agents: RawAgents,
}

pub fn validate_identifier(value: &str, label: &str) -> Result<(), AppError> {
    let bytes = value.as_bytes();
    let valid = (1..=255).contains(&bytes.len())
        && bytes.first().is_some_and(u8::is_ascii_alphanumeric)
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
    if valid {
        Ok(())
    } else {
        Err(AppError::configuration(format!("invalid {label}: {value}")))
    }
}

fn validate_roots(
    provider: RawProvider,
    provider_name: Provider,
) -> Result<Vec<PathBuf>, AppError> {
    if provider.roots.is_empty() {
        return Err(AppError::configuration(format!(
            "provider {provider_name} roots must not be empty"
        )));
    }
    let mut unique = HashSet::with_capacity(provider.roots.len());
    for root in &provider.roots {
        if !root.is_absolute() {
            return Err(AppError::configuration(format!(
                "provider {provider_name} root is not absolute: {}",
                root.display()
            )));
        }
        if !unique.insert(root) {
            return Err(AppError::configuration(format!(
                "provider {provider_name} has duplicate root: {}",
                root.display()
            )));
        }
    }
    Ok(provider.roots)
}

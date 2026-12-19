//! Typed node configuration shared by CLI, MCP and application operations.
use crate::AppError;
use crate::provider::{Provider, ProviderRoots};
use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

mod agent;
mod analytics;
mod assistant;
mod connection;
pub mod connector_package;
mod connectors;
mod decisions;
mod document;
mod embeddings;
pub mod init;
mod loading;
mod qdrant;
mod reasoning;
mod reranking;
pub mod settings;
pub mod setup;
#[cfg(test)]
mod tests;
mod usage;

pub use agent::{Agent, PluginSource, Removal};
pub use analytics::{Analytics, HomeTimeZone, HomeTimeZoneSource};
pub use assistant::{Assistant, Background, ReasoningEffort};
pub use connection::{ConnectionState, ServerConnection};
pub use connectors::{ConfiguredConnector, InboxFormat, LegacyInbox, SignedConnector};
pub use decisions::{DecisionService, Decisions};
pub use document::validate_identifier;
pub use embeddings::{Embeddings, validate_service};
pub use loading::{default_path, load};
pub use qdrant::QdrantConfig;
pub use reasoning::{REASONING_TOKENS, Reasoning};
pub use reranking::Reranking;
pub use usage::{DEFAULT_USAGE_RETENTION_DAYS, Usage};

const DEFAULT_SINCE_DAYS: u32 = 90;
const MAX_SINCE_DAYS: u32 = 36_500;
/// Sources `mash index` parses at once unless `[index] parallel_reads`
/// says: enough to overlap one file's reading with another's parsing, few
/// enough not to crowd a disk other work is using.
pub const DEFAULT_PARALLEL_READS: usize = 3;
const MAX_PARALLEL_READS: u32 = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedConfig {
    pub analytics: Analytics,
    pub embeddings: Embeddings,
    pub reranking: Reranking,
    /// The model behind the dashboard's assistant, when one is configured.
    pub assistant: Option<Assistant>,
    /// The decision service that counts friction in Your month, when one is
    /// configured.
    pub decisions: Option<Decisions>,
    pub qdrant: QdrantConfig,
    pub attachments: crate::attachments::Configuration,
    pub redaction: crate::redaction::Settings,
    pub records: crate::records::capture::Policy,
    pub path: PathBuf,
    pub loaded: bool,
    pub shared: Option<SharedConfig>,
    pub views: crate::views::config::Configuration,
    pub providers: ProviderRoots,
    pub connectors: BTreeMap<String, ConfiguredConnector>,
    pub since_days: Option<u32>,
    /// Sources `mash index` parses at once (`[index] parallel_reads`).
    pub parallel_reads: usize,
    /// Agents that `mash init` registered Mash with (`[agents] connected`).
    /// `status --installation` expects them even if a registration is removed;
    /// empty when the configuration predates the field.
    pub connected_agents: Vec<crate::config::Agent>,
    /// How long this computer's usage log keeps a call (`[usage]`).
    pub usage: Usage,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SharedConfig {
    pub group_id: String,
    pub node_id: String,
    pub api_url: String,
    pub token_env: String,
    /// Whether uploads mask credentials; set from `[redaction]`, not this table.
    #[serde(skip)]
    pub publication_redaction: crate::redaction::Policy,
}

impl SharedConfig {
    /// This node's API token: the variable `token_env` names, or the copy a
    /// join saved for it under Mash's own directory.
    pub fn token(&self) -> Option<String> {
        secret(&self.token_env)
    }

    /// This node's token, or an error naming both places Mash reads it from.
    /// A shell can set the variable, but an app such as Raycast or the
    /// desktop app, or a service, starts without the shell's environment and
    /// finds only the saved copy, so the message names that too.
    pub fn required_token(&self) -> Result<String, AppError> {
        self.token().ok_or_else(|| {
            let saved = saved_tokens()
                .map_or_else(|| "~/.mash/node.env".to_owned(), |path| path.display().to_string());
            AppError::shared(format!(
                "this node's API token is not available: set {name}, or save it as {name}=<token> in {saved}, where apps and services also find it (`mash init --join` saves it there)",
                name = self.token_env
            ))
        })
    }

    /// Whether this node has a credential saved by `mash init --join`.
    pub fn has_saved_token(&self) -> bool {
        saved_tokens().is_some_and(|path| saved_token(&path, &self.token_env).is_some())
    }
}

/// A credential by the name of its environment variable: the variable itself,
/// or the copy saved under Mash's own directory.
pub fn secret(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .filter(|token| !token.is_empty())
        .or_else(|| saved_token(&saved_tokens()?, name))
}

/// Where `mash init --join` keeps a node token, readable only by the user, so
/// a joined machine needs no shell profile edit.
pub fn saved_tokens() -> Option<std::path::PathBuf> {
    crate::platform::mash_home().map(|home| home.join("node.env"))
}

fn saved_token(path: &std::path::Path, name: &str) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()?
        .lines()
        .find_map(|line| {
            line.strip_prefix(name)?
                .strip_prefix('=')
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        })
}

/// Save `name=token` in `path`, replacing an earlier value for that name and
/// keeping the others.
pub fn save_token(path: &std::path::Path, name: &str, token: &str) -> Result<(), AppError> {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let prefix = format!("{name}=");
    let mut text = String::new();
    for line in existing.lines().filter(|line| !line.starts_with(&prefix)) {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(&prefix);
    text.push_str(token);
    text.push('\n');
    crate::platform::write_private(path, &text, 0o600).map_err(AppError::io)
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
pub struct ConfigurationStatus {
    analytics: Analytics,
    /// The time zone Insights counts months, days and hours in.
    home_time_zone: HomeTimeZone,
    embeddings: Embeddings,
    reranking: Reranking,
    qdrant: QdrantConfig,
    attachments: crate::attachments::Configuration,
    redaction: crate::redaction::Settings,
    records: crate::records::capture::Policy,
    path: PathBuf,
    loaded: bool,
    views: crate::views::config::Configuration,
    #[serde(rename = "server")]
    shared: Option<SharedConfig>,
    providers: BTreeMap<Provider, ProviderStatus>,
    index: IndexStatus,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct ProviderStatus {
    roots: Vec<PathBuf>,
}

#[derive(Debug, Serialize, schemars::JsonSchema)]
struct IndexStatus {
    since_days: Option<u32>,
}

impl ResolvedConfig {
    pub fn status(&self) -> ConfigurationStatus {
        ConfigurationStatus {
            analytics: self.analytics.clone(),
            home_time_zone: self.analytics.home_time_zone(),
            embeddings: self.embeddings.clone(),
            reranking: self.reranking.clone(),
            qdrant: self.qdrant.clone(),
            attachments: self.attachments.clone(),
            redaction: self.redaction,
            records: self.records.clone(),
            path: self.path.clone(),
            loaded: self.loaded,
            views: self.views.clone(),
            shared: self.shared.clone(),
            providers: self
                .providers
                .iter()
                .map(|(&provider, roots)| {
                    (
                        provider,
                        ProviderStatus {
                            roots: roots.clone(),
                        },
                    )
                })
                .collect(),
            index: IndexStatus {
                since_days: self.since_days,
            },
        }
    }
}

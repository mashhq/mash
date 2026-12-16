//! Strict server settings, bounded loading and configured node identities.
use super::Identity;
use crate::AppError;
use crate::views::qdrant as qdrant_index;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::Path;

mod annotation;
mod assistant;
mod diagnostics;
mod insights;
mod usage;
pub use annotation::{
    Annotation, DEFAULT_EFFORT, DEFAULT_ESTIMATE_MARGIN_PERCENT, DEFAULT_REASONING_HEADROOM,
    GroupAnnotation,
};
pub use assistant::{Assistant, GroupAssistant};
pub use diagnostics::Diagnostics;
pub use usage::Usage;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorizedNode {
    group_id: String,
    node_id: String,
    /// Environment variable holding the node's token.
    #[serde(default)]
    token_env: Option<String>,
    /// BLAKE3 of the node's token, for a node added with `--add-node`: the
    /// server then keeps no copy of the token itself.
    #[serde(default)]
    token_hash: Option<String>,
}

/// Whether `group_id/node_id` is already a node of this server, in its
/// configuration or added with a join string in any state.
pub fn has_node(config: &Configuration, group_id: &str, node_id: &str) -> bool {
    configured(config)
        .iter()
        .any(|(group, node)| group == group_id && node == node_id)
        || config
            .added
            .nodes
            .iter()
            .any(|node| node.group_id == group_id && node.node_id == node_id)
}

/// The machines named in the operator's own configuration file.
pub fn configured(config: &Configuration) -> Vec<(String, String)> {
    config
        .nodes
        .iter()
        .map(|node| (node.group_id.clone(), node.node_id.clone()))
        .collect()
}

/// The machines added with join strings, as the server last read them.
pub fn added(config: &Configuration) -> &super::enrollment::Added {
    &config.added
}

/// The identity of a member of this server.
pub fn member(group_id: &str, node_id: &str) -> Identity {
    Identity {
        group_id: group_id.to_owned(),
        node_id: node_id.to_owned(),
        generation: crate::semantic::SHARED_EMBEDDING_GENERATION.to_owned(),
        dimensions: 384,
    }
}

/// Every member of every group: configured machines and added ones in any
/// state. A machine waiting to join or removed still has its own history
/// database, and a removed machine's chats stay searchable until deleted.
pub fn members(config: &Configuration) -> Vec<Identity> {
    let mut members = config
        .nodes
        .iter()
        .map(|node| member(&node.group_id, &node.node_id))
        .chain(
            config
                .added
                .nodes
                .iter()
                .map(|node| member(&node.group_id, &node.node_id)),
        )
        .collect::<Vec<_>>();
    members.sort_by(|a, b| (&a.group_id, &a.node_id).cmp(&(&b.group_id, &b.node_id)));
    members.dedup_by(|a, b| a.group_id == b.group_id && a.node_id == b.node_id);
    members
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    /// Environment variable containing the server-only PostgreSQL connection URL.
    pub database_url_env: String,
    /// Separate least-privilege PostgreSQL login for analytical SELECT queries.
    pub analytics_database_url_env: String,
    /// Environment variable naming where this server's own Mash Insights
    /// runtime listens. Unset, machines need a local runtime for charts.
    pub insights_url_env: Option<String>,
    /// Environment variable holding the token that runtime asks of every
    /// request. Unset where only this server can reach the runtime.
    pub insights_token_env: Option<String>,
    /// Private service state and the exclusive service owner lock.
    data_dir: Option<std::path::PathBuf>,
    version: u32,
    #[serde(default)]
    pub(super) views: View,
    #[serde(default)]
    pub(super) embeddings: crate::config::Embeddings,
    #[serde(default = "default_listen")]
    pub listen: SocketAddr,
    pub qdrant_url_env: Option<String>,
    pub qdrant_grpc_url_env: Option<String>,
    pub(super) qdrant_api_key_env: Option<String>,
    #[serde(default = "default_upload_mib")]
    max_upload_mib: u64,
    #[serde(default)]
    pub(super) qdrant_memory: qdrant_index::MemoryTier,
    #[serde(default = "default_uploads")]
    pub max_concurrent_uploads: usize,
    #[serde(default)]
    pub redaction: Redaction,
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub diagnostics: Diagnostics,
    /// The model service chats are annotated with, for the groups that opted in.
    #[serde(default)]
    pub annotation: Option<Annotation>,
    /// The model service the gateway sends the dashboard's requests to.
    #[serde(default)]
    pub assistant: Option<Assistant>,
    nodes: Vec<AuthorizedNode>,
    /// Machines added with join strings, read from the file beside this one.
    #[serde(skip)]
    added: super::enrollment::Added,
}
/// Where the server masks recognizable credentials; each defaults on.
#[derive(Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Redaction {
    /// HTTP read responses: search candidates, chats, view and attachments.
    pub responses: bool,
}
impl Default for Redaction {
    fn default() -> Self {
        Self { responses: true }
    }
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct View {
    pub(super) build: crate::views::config::Build,
    pub(super) query: Query,
}
/// Retrieval policy for shared candidates, independent of collection construction.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Query {
    pub(super) vector_search: qdrant_index::VectorIndex,
    /// Complete query defaults for named groups; other groups inherit `vector_search`.
    pub(super) groups: HashMap<String, qdrant_index::VectorIndex>,
}
fn default_upload_mib() -> u64 {
    64
}
fn default_uploads() -> usize {
    4
}
fn default_listen() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 8787))
}
impl Configuration {
    pub fn data_dir(&self) -> Result<std::path::PathBuf, AppError> {
        match &self.data_dir {
            Some(path) if path.is_absolute() => Ok(path.clone()),
            Some(_) => Err(AppError::configuration("data_dir must be an absolute path")),
            None => Ok(crate::platform::mash_home()
                .ok_or_else(|| AppError::configuration("platform data directory is unavailable"))?
                .join("server")),
        }
    }

    pub fn database_url(&self) -> Result<String, AppError> {
        env_name(&self.database_url_env)?;
        std::env::var(&self.database_url_env).map_err(|_| {
            AppError::configuration(format!(
                "set {} to the PostgreSQL connection URL",
                self.database_url_env
            ))
        })
    }

    pub fn analytics_database_url(&self) -> Result<String, AppError> {
        env_name(&self.analytics_database_url_env)?;
        std::env::var(&self.analytics_database_url_env).map_err(|_| {
            AppError::configuration(format!(
                "set {} to the analytical PostgreSQL connection URL",
                self.analytics_database_url_env
            ))
        })
    }

    pub(super) fn max_upload_bytes(&self) -> Result<u64, AppError> {
        self.max_upload_mib
            .checked_mul(1024 * 1024)
            .ok_or_else(|| AppError::configuration("max_upload_mib exceeds platform capacity"))
    }
}

/// The Qdrant endpoint a required setting names: the setting must be present,
/// name a valid variable, and that variable must be set.
pub(super) fn required_endpoint(
    name: Option<&String>,
    setting: &str,
    protocol: &str,
) -> Result<String, AppError> {
    let name = name.ok_or_else(|| AppError::configuration(format!("Qdrant requires {setting}")))?;
    env_name(name)?;
    std::env::var(name).map_err(|_| {
        AppError::configuration(format!("set {name} to the Qdrant {protocol} endpoint"))
    })
}

pub(super) fn env_name(name: &str) -> Result<(), AppError> {
    if name.is_empty()
        || !name
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_alphabetic() || b == b'_' || (i > 0 && b.is_ascii_digit()))
    {
        return Err(AppError::configuration(
            "invalid credential environment variable name",
        ));
    }
    Ok(())
}
pub fn identities(config: &Configuration) -> Result<HashMap<blake3::Hash, Identity>, AppError> {
    validate_settings(config)?;
    let mut result = HashMap::new();
    let mut unique = HashSet::new();
    for node in &config.nodes {
        crate::config::validate_identifier(&node.group_id, "group_id")?;
        crate::config::validate_identifier(&node.node_id, "node_id")?;
        let hash = configured_hash(node)?;
        if !unique.insert((&node.group_id, &node.node_id))
            || result
                .insert(hash, member(&node.group_id, &node.node_id))
                .is_some()
        {
            return Err(AppError::configuration(
                "each node identity and API token must be unique",
            ));
        }
    }
    added_identities(config, &mut unique, &mut result)?;
    Ok(result)
}

/// The server-wide settings `identities` checks before reading any node.
fn validate_settings(config: &Configuration) -> Result<(), AppError> {
    config.views.query.vector_search.validate()?;
    config.embeddings.validate()?;
    config.data_dir()?;
    env_name(&config.database_url_env)?;
    env_name(&config.analytics_database_url_env)?;
    insights::validate(config)?;
    config.usage.validate()?;
    config.diagnostics.validate()?;
    if let Some(annotation) = &config.annotation {
        annotation.validate()?;
    }
    if let Some(assistant) = &config.assistant {
        assistant.validate()?;
    }
    for (group, policy) in &config.views.query.groups {
        crate::config::validate_identifier(group, "group_id")?;
        policy.validate()?;
        if !config.nodes.iter().any(|node| &node.group_id == group) {
            return Err(AppError::configuration(
                "views query defaults name an unconfigured group",
            ));
        }
    }
    if !(1..=4096).contains(&config.max_upload_mib) {
        return Err(AppError::configuration(
            "max_upload_mib must be between 1 and 4096",
        ));
    }
    if !(1..=16).contains(&config.max_concurrent_uploads) {
        return Err(AppError::configuration(
            "max_concurrent_uploads must be between 1 and 16",
        ));
    }
    if config.version != 1 || (config.nodes.is_empty() && config.added.nodes.is_empty()) {
        return Err(AppError::configuration(
            "server requires version 1 and configured nodes",
        ));
    }
    Ok(())
}

/// The token hash of a node in the operator's own configuration: from the
/// variable it names, or written as a hash.
fn configured_hash(node: &AuthorizedNode) -> Result<blake3::Hash, AppError> {
    Ok(match (&node.token_env, &node.token_hash) {
        (Some(name), None) => {
            env_name(name)?;
            let token = std::env::var(name).map_err(|_| {
                AppError::configuration(format!("set {name} to the node's API token"))
            })?;
            if token.len() < 32
                || token.len() > 4096
                || !token.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err(AppError::configuration(
                    "API tokens require 32..4096 printable ASCII bytes",
                ));
            }
            blake3::hash(token.as_bytes())
        }
        (None, Some(hex)) => blake3::Hash::from_hex(hex)
            .map_err(|_| AppError::configuration("token_hash must be 64 hexadecimal characters"))?,
        _ => {
            return Err(AppError::configuration(
                "each node needs exactly one of token_env and token_hash",
            ));
        }
    })
}

/// Machines added with join strings: each name is unique with the configured
/// ones, and only a joined machine that was not removed holds a working token.
fn added_identities<'a>(
    config: &'a Configuration,
    unique: &mut HashSet<(&'a String, &'a String)>,
    result: &mut HashMap<blake3::Hash, Identity>,
) -> Result<(), AppError> {
    for node in &config.added.nodes {
        if !unique.insert((&node.group_id, &node.node_id)) {
            return Err(AppError::configuration(
                "each node identity and API token must be unique",
            ));
        }
        let Some(hex) = node
            .token_hash
            .as_ref()
            .filter(|_| node.removed_at.is_none())
        else {
            continue;
        };
        let hash = blake3::Hash::from_hex(hex)
            .map_err(|_| AppError::configuration("token_hash must be 64 hexadecimal characters"))?;
        if result
            .insert(hash, member(&node.group_id, &node.node_id))
            .is_some()
        {
            return Err(AppError::configuration(
                "each node identity and API token must be unique",
            ));
        }
    }
    Ok(())
}
pub async fn load(path: &Path) -> Result<Configuration, AppError> {
    let path = path.to_path_buf();
    crate::blocking(move || {
        use std::io::Read;
        if !std::fs::metadata(&path)
            .map_err(|_| AppError::configuration("could not inspect server configuration"))?
            .is_file()
        {
            return Err(AppError::configuration(
                "server configuration must be a regular file",
            ));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&path)
            .map_err(|_| AppError::configuration("could not open server configuration"))?
            .take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| AppError::configuration("could not read server configuration"))?;
        if bytes.len() > 65536 {
            return Err(AppError::configuration(
                "server configuration exceeds 65536 bytes",
            ));
        }
        let contents = std::str::from_utf8(&bytes)
            .map_err(|_| AppError::configuration("server configuration must be UTF-8 TOML"))?;
        let mut config: Configuration = toml::from_str(contents)
            .map_err(|_| AppError::configuration("invalid server configuration"))?;
        // Machines added with join strings; the file holds hashes only.
        config.added = super::enrollment::read(&path)?;
        Ok(config)
    })
    .await
}

#[cfg(test)]
mod tests {
    #[test]
    fn durable_memory_is_default_and_profiles_are_strict() {
        let default: super::Configuration =
            toml::from_str("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]")
                .unwrap();
        assert_eq!(
            default.qdrant_memory,
            crate::views::qdrant::MemoryTier::Durable
        );
        for profile in ["durable", "cached", "cold"] {
            let text = format!(
                "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\nqdrant_memory='{profile}'"
            );
            assert!(toml::from_str::<super::Configuration>(&text).is_ok());
        }
        for profile in ["ram", "pinned", "disk"] {
            let text = format!(
                "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\nqdrant_memory='{profile}'"
            );
            assert!(toml::from_str::<super::Configuration>(&text).is_err());
        }
    }
    use super::*;

    #[test]
    fn removed_remote_embeddings_settings_are_rejected() {
        for setting in [
            "[embeddings]\nmodel='test'\ndimensions=384",
            "[redaction]\nremote_embeddings=false",
        ] {
            let error = toml::from_str::<Configuration>(&format!(
                "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n{setting}"
            ))
            .err()
            .expect("removed setting");
            assert!(
                error.message().contains("unknown field") || error.message().contains("backend"),
                "{error}"
            );
        }
    }

    #[test]
    fn remote_embeddings_are_configurable() {
        let config: Configuration = toml::from_str(
            "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n[embeddings]\nbackend='remote'\nurl='https://example.com/embed'\ntoken_env='MASH_TEST_TOKEN'\ntimeout_seconds=120",
        )
        .unwrap();
        assert!(matches!(
            config.embeddings,
            crate::config::Embeddings::Remote { .. }
        ));
        let default: Configuration =
            toml::from_str("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]")
                .unwrap();
        assert_eq!(default.embeddings, crate::config::Embeddings::default());
    }

    #[test]
    fn redaction_switches_default_on_and_reject_unknown_keys() {
        let default: Configuration =
            toml::from_str("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]")
                .unwrap();
        assert!(default.redaction.responses);
        let off: Configuration =
            toml::from_str("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n[redaction]\nresponses=false").unwrap();
        assert!(!off.redaction.responses);
        assert!(
            toml::from_str::<Configuration>("version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n[redaction]\noutput=false")
                .is_err()
        );
    }

    #[test]
    fn vector_query_policy_is_independent_of_views_build_identity() {
        let default: View = toml::from_str("").unwrap();
        let hnsw: View =
            toml::from_str("[query.vector_search]\nalgorithm = 'hnsw'\nef_runtime = 80").unwrap();
        assert_eq!(
            default.query.vector_search,
            qdrant_index::VectorIndex::Hnsw { ef_runtime: 200 }
        );
        assert_eq!(
            hnsw.query.vector_search,
            qdrant_index::VectorIndex::Hnsw { ef_runtime: 80 }
        );
        assert_eq!(default.build, hnsw.build);
        let exact: View = toml::from_str("[query.vector_search]\nalgorithm = 'exact'").unwrap();
        assert_eq!(
            exact.query.vector_search,
            qdrant_index::VectorIndex::Exact {}
        );
        assert_eq!(default.build, exact.build);
        hnsw.query.vector_search.validate().unwrap();
        let omitted_ef: View = toml::from_str("[query.vector_search]\nalgorithm = 'hnsw'").unwrap();
        assert_eq!(
            omitted_ef.query.vector_search,
            qdrant_index::VectorIndex::Hnsw { ef_runtime: 200 }
        );
    }

    #[test]
    fn group_query_defaults_are_typed_and_reject_unconfigured_groups_before_credentials() {
        let text = "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[{group_id='team',node_id='node',token_env='MASH_QUERY_TEST_TOKEN'}]\n[views.query.groups.team]\nalgorithm='hnsw'\nef_runtime=80\n";
        let config: Configuration = toml::from_str(text).unwrap();
        assert_eq!(
            config.views.query.groups["team"],
            qdrant_index::VectorIndex::Hnsw { ef_runtime: 80 }
        );
        assert_eq!(
            config.views.query.vector_search,
            qdrant_index::VectorIndex::default()
        );
        assert_eq!(config.views.build, crate::views::config::Build::default());
        let unknown: Configuration =
            toml::from_str(&text.replace("groups.team", "groups.unknown")).unwrap();
        assert!(
            identities(&unknown)
                .err()
                .unwrap()
                .error
                .message
                .contains("unconfigured group")
        );
        let invalid: Configuration =
            toml::from_str(&text.replace("ef_runtime=80", "ef_runtime=0")).unwrap();
        assert!(
            identities(&invalid)
                .err()
                .unwrap()
                .error
                .message
                .contains("ef_runtime")
        );
    }

    #[tokio::test]
    async fn added_nodes_are_known_by_the_hash_of_their_token_only() {
        use super::super::enrollment;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("server.toml");
        std::fs::write(
            &path,
            "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[]\n",
        )
        .unwrap();
        // Nothing added yet: the configuration alone names no node.
        assert!(identities(&load(&path).await.unwrap()).is_err());
        let token = "0123456789abcdef0123456789abcdef";
        let hash = blake3::hash(token.as_bytes()).to_hex().to_string();
        let now = enrollment::now();
        enrollment::update(&path, |added| {
            let secret = enrollment::add(added, &[], "team", "laptop", now)?;
            enrollment::redeem(added, &secret, &hash, now).unwrap();
            enrollment::add(added, &[], "team", "desktop", now)
        })
        .unwrap();
        let config = load(&path).await.unwrap();
        assert!(has_node(&config, "team", "laptop") && has_node(&config, "team", "desktop"));
        assert!(!has_node(&config, "team", "phone"));
        // The waiting machine is a member with no working token yet.
        let known = identities(&config).unwrap();
        assert_eq!(known.len(), 1);
        assert_eq!(known[&blake3::hash(token.as_bytes())].node_id, "laptop");
        assert_eq!(members(&config).len(), 2);
        // A removed machine stays a member but its token stops working.
        enrollment::update(&path, |added| {
            enrollment::remove(added, "team", "laptop", now)
        })
        .unwrap();
        let config = load(&path).await.unwrap();
        assert!(identities(&config).unwrap().is_empty());
        assert_eq!(members(&config).len(), 2);
        for node in [
            "{group_id='team',node_id='x'}",
            "{group_id='team',node_id='x',token_env='MASH_X',token_hash='00'}",
            "{group_id='team',node_id='x',token_hash='not-hex'}",
        ] {
            let config: Configuration = toml::from_str(&format!(
                "version=1\ndatabase_url_env='MASH_TEST_DATABASE_URL'\nanalytics_database_url_env='MASH_TEST_ANALYTICS_DATABASE_URL'\nnodes=[{node}]\n"
            ))
            .unwrap();
            assert!(identities(&config).is_err(), "{node}");
        }
    }

    #[test]
    fn vector_query_policy_rejects_invalid_or_misplaced_fields() {
        for text in [
            "[query.vector_search]\nalgorithm = 'unknown'",
            "[query.vector_search]\nalgorithm = 'exact'\nef_runtime = 80",
            "[query.vector_search]\nalgorithm = 'hnsw'\nm = 16",
            "[build.vector_search]\nalgorithm = 'hnsw'",
            "[query]\nlimit = 10",
        ] {
            assert!(toml::from_str::<View>(text).is_err(), "accepted {text}");
        }
        for ef in [0, 4097] {
            let views: View = toml::from_str(&format!(
                "[query.vector_search]\nalgorithm = 'hnsw'\nef_runtime = {ef}"
            ))
            .unwrap();
            assert!(views.query.vector_search.validate().is_err());
        }
    }
}

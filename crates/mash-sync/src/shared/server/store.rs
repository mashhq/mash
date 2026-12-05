//! PostgreSQL owns history. Qdrant holds its replayable search index.
use super::Identity;
use super::configuration::{Configuration, env_name, required_endpoint};
use crate::AppError;
use crate::history::HistoryStore;
use crate::history::{self, Head};
use crate::shared::{Freshness, NodeFreshness, protocol};
use crate::storage::Counts;
use crate::views::qdrant::{self as qdrant_index, NodeViews};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

mod analytics;
mod archive;
mod catalog;
mod fingerprints;
mod forget;
mod readiness;
mod records;
mod replay;
mod retire;
mod search;
pub use catalog::without_subagents;
pub use retire::Retired;
#[cfg(any(test, feature = "test-support"))]
pub use {replay::ReplayFault, retire::RetireFault};
mod membership;
mod ownership;
pub use membership::Published;
mod ingestion;
mod sync;

/// Serializes publications per node while other nodes proceed.
type NodeLock = Arc<tokio::sync::Mutex<()>>;

/// Runs independent per-node work concurrently. Input order is preserved and the first
/// error cancels the rest, so one slow or unavailable node cannot serialize the others.
async fn fan_out<T, U, I, F, Fut>(items: I, work: F) -> Result<Vec<U>, AppError>
where
    I: IntoIterator<Item = T>,
    F: FnMut(T) -> Fut,
    Fut: std::future::Future<Output = Result<U, AppError>>,
{
    futures_util::future::try_join_all(items.into_iter().map(work)).await
}

#[derive(Clone)]
pub struct Store {
    history: HistoryStore,
    members: Arc<std::sync::Mutex<HashSet<(String, String)>>>,
    owner: Option<Arc<mash_model::file_lock::FileLock>>,
    models: Option<std::path::PathBuf>,
    views: qdrant_index::Store,
    max_upload_bytes: u64,
    embeddings: crate::config::Embeddings,
    nodes: Arc<std::sync::Mutex<HashMap<(String, String), NodeLock>>>,
    /// Serializes the short read-check-write that stamps node views. Distinct
    /// from `nodes`: certification may not run under the publication lock.
    views_writes: Arc<std::sync::Mutex<HashMap<(String, String), NodeLock>>>,
    /// Replays are whole-group bulk writes; their threshold is group-wide.
    replays: Arc<std::sync::Mutex<HashMap<String, NodeLock>>>,
    /// Whether HTTP read responses mask recognizable credentials.
    responses: crate::redaction::Policy,
    /// Where committed publications are announced to listening dashboards.
    events: Arc<super::events::Hub>,
    #[cfg(any(test, feature = "test-support"))]
    replay_fault: Option<ReplayFault>,
    #[cfg(any(test, feature = "test-support"))]
    retire_fault: Option<RetireFault>,
    /// Test hook: fail views certification after a committed silver write.
    #[cfg(any(test, feature = "test-support"))]
    views_interruption: bool,
    /// Test hook: fail after documents were written but before they are
    /// certified, leaving a partially written view behind.
    #[cfg(any(test, feature = "test-support"))]
    views_partial_interruption: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// Open the store for every member of every group: machines with a working
/// token, and added machines that are waiting to join or were removed.
pub async fn initialize(
    config: &Configuration,
    members: &[Identity],
    activate_views: bool,
    activate_query: bool,
    activate_memory: bool,
) -> Result<Store, AppError> {
    let groups: HashSet<_> = members.iter().map(|id| id.group_id.clone()).collect();
    let groups = groups.into_iter().collect::<Vec<_>>();
    let url = required_endpoint(config.qdrant_url_env.as_ref(), "qdrant_url_env", "HTTP")?;
    let grpc = config.qdrant_grpc_url_env.as_ref();
    let grpc_url = required_endpoint(grpc, "qdrant_grpc_url_env", "gRPC")?;
    let key = config
        .qdrant_api_key_env
        .as_ref()
        .map(|name| {
            env_name(name)?;
            std::env::var(name)
                .map_err(|_| AppError::configuration(format!("set {name} to the Qdrant API key")))
        })
        .transpose()?;
    let root = config.data_dir()?;
    let owner = crate::blocking(move || ownership::claim(&root)).await?;
    let history = HistoryStore::open(&config.database_url()?).await?;
    for identity in members {
        history.admit(identity).await?;
    }
    let views = qdrant_index::Store::connect(
        (&url, &grpc_url),
        key.as_deref(),
        &groups,
        384,
        RESPONSE_BYTES,
        config.views.query.vector_search,
        qdrant_index::MemoryPolicy {
            tier: config.qdrant_memory,
            activate: activate_memory,
        },
    )
    .await?
    .with_build(config.views.build.clone());
    ownership::mark(&views, &groups, activate_views).await?;
    let mut selected = HashSet::new();
    for identity in members {
        if selected.insert(&identity.group_id) {
            let group_store = views.clone().with_query(
                config
                    .views
                    .query
                    .groups
                    .get(&identity.group_id)
                    .copied()
                    .unwrap_or(config.views.query.vector_search),
            );
            group_store.select_views(identity, activate_views).await?;
            group_store.select_query(identity, activate_query).await?;
        }
    }
    let mut store = Store::new(history, views, config.max_upload_bytes()?, members);
    store.owner = Some(Arc::new(owner));
    Ok(store.with_embeddings(config.embeddings.clone()))
}

/// Bound on one Qdrant response; documents are read a page at a time.
const RESPONSE_BYTES: usize = 64 * 1024 * 1024;

impl Store {
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_views_interruption(mut self) -> Self {
        self.views_interruption = true;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_views_partial_interruption(self) -> Self {
        self.views_partial_interruption
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_views_partial_interruption(&self) {
        self.views_partial_interruption
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn new(
        history: HistoryStore,
        views: qdrant_index::Store,
        max_upload_bytes: u64,
        members: &[Identity],
    ) -> Self {
        Self {
            history,
            members: Arc::new(std::sync::Mutex::new(
                members
                    .iter()
                    .map(|id| (id.group_id.clone(), id.node_id.clone()))
                    .collect(),
            )),
            owner: None,
            models: None,
            views,
            max_upload_bytes,
            embeddings: crate::config::Embeddings::default(),
            nodes: Arc::default(),
            views_writes: Arc::default(),
            replays: Arc::default(),
            responses: crate::redaction::Policy::ON,
            events: Arc::default(),
            #[cfg(any(test, feature = "test-support"))]
            replay_fault: None,
            #[cfg(any(test, feature = "test-support"))]
            retire_fault: None,
            #[cfg(any(test, feature = "test-support"))]
            views_interruption: false,
            #[cfg(any(test, feature = "test-support"))]
            views_partial_interruption: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                false,
            )),
        }
    }

    pub fn with_embeddings(mut self, embeddings: crate::config::Embeddings) -> Self {
        self.embeddings = embeddings;
        self
    }

    pub fn with_response_redaction(mut self, responses: crate::redaction::Policy) -> Self {
        self.responses = responses;
        self.views = self.views.with_response_redaction(responses);
        self
    }

    pub fn events(&self) -> &super::events::Hub {
        &self.events
    }

    pub fn responses(&self) -> crate::redaction::Policy {
        self.responses
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn unavailable() -> Self {
        Self::new(
            HistoryStore::unavailable(),
            qdrant_index::Store::unavailable(),
            64 * 1024 * 1024,
            &[],
        )
    }

    pub fn max_node_bytes(&self) -> u64 {
        self.max_upload_bytes
    }

    /// Serializes the views stamp check with its write, so a slow
    /// certification cannot overwrite a newer one after the guard has passed.
    pub async fn views_write_guard(
        &self,
        identity: &Identity,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>, AppError> {
        let lock = self
            .views_writes
            .lock()
            .map_err(|_| AppError::internal("shared views write locks are poisoned"))?
            .entry((identity.group_id.clone(), identity.node_id.clone()))
            .or_default()
            .clone();
        Ok(lock.lock_owned().await)
    }

    /// One publication per node at a time within this process.
    async fn lock(
        &self,
        identity: &Identity,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>, AppError> {
        let lock = self
            .nodes
            .lock()
            .map_err(|_| AppError::internal("shared node locks are poisoned"))?
            .entry((identity.group_id.clone(), identity.node_id.clone()))
            .or_default()
            .clone();
        Ok(lock.lock_owned().await)
    }

    /// One whole-group replay at a time: the bulk threshold is collection-wide.
    async fn replay_lock(
        &self,
        group_id: &str,
    ) -> Result<tokio::sync::OwnedMutexGuard<()>, AppError> {
        let lock = self
            .replays
            .lock()
            .map_err(|_| AppError::internal("shared replay locks are poisoned"))?
            .entry(group_id.to_owned())
            .or_default()
            .clone();
        Ok(lock.lock_owned().await)
    }

    pub fn history(&self) -> &HistoryStore {
        &self.history
    }

    pub fn with_models(mut self, models: std::path::PathBuf) -> Self {
        self.models = Some(models);
        self
    }

    async fn heads(&self, group: &str) -> Result<BTreeMap<String, Head>, AppError> {
        self.history.heads(group).await
    }

    async fn head(&self, identity: &Identity) -> Result<Option<Head>, AppError> {
        self.history.head(identity).await
    }

    /// Stage views without certifying them. Used by tests that reconstruct a
    /// certification which lost the race with a newer commit.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn put_views(&self, identity: &Identity, views: &NodeViews) -> Result<(), AppError> {
        self.views.put_node_views(identity, views).await
    }

    pub async fn status(&self, identity: &Identity) -> Result<Counts, AppError> {
        let mut counts = self.history.counts(identity).await?;
        counts.embeddings = self
            .views
            .node_views(identity)
            .await?
            .filter(|views| views.compatible(&self.views, identity))
            .map_or(0, |views| views.embeddings());
        Ok(counts)
    }

    /// View usable for this node: built with the group recipe and model space.
    pub async fn compatible_views(
        &self,
        identity: &Identity,
    ) -> Result<Option<NodeViews>, AppError> {
        Ok(self
            .views
            .node_views(identity)
            .await?
            .filter(|views| views.compatible(&self.views, identity)))
    }

    /// One node's publication state, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn state(&self, identity: &Identity) -> Result<protocol::NodeState, AppError> {
        let head = self.history.head(identity).await?;
        let tombstones = self.history.tombstones(identity).await?;
        // A process with superseded views settings must not steer node publication.
        self.views.views_configuration(identity).await?;
        Ok(protocol::NodeState {
            publication_version: head
                .as_ref()
                .map_or_else(String::new, |h| h.version.clone()),
            views_build: self.views.build().clone(),
            silver_revision: head.as_ref().and_then(|h| h.silver_revision.clone()),
            source_silver: head.as_ref().and_then(|h| h.source_silver.clone()),
            instance: head.as_ref().map(|h| h.instance.clone()),
            revision: head.as_ref().map_or(0, |h| h.revision),
            tombstones,
        })
    }

    pub async fn freshness(&self, identity: &Identity) -> Result<Freshness, AppError> {
        let group_views = self.views.views_configuration(identity).await?;
        let heads = self.heads(&identity.group_id).await?;
        let mut nodes = Vec::new();
        for (node_id, head) in heads {
            let node = Identity {
                node_id: node_id.clone(),
                ..identity.clone()
            };
            let mut counts = self.history.counts(&node).await?;
            let views = self.views.node_views(&node).await?;
            let silver = head.silver_revision.as_ref();
            let readiness::Readiness {
                lexical_current,
                views_current,
                artifacts,
            } = self.readiness(&node, views.as_ref(), &head);
            counts.embeddings = views
                .as_ref()
                .filter(|g| g.compatible(&self.views, &node))
                .map_or(0, NodeViews::embeddings);
            let build = self.views.build();
            nodes.push(NodeFreshness {
                artifacts: Some(artifacts),
                lexical_manifest: lexical_current
                    .then(|| silver.cloned())
                    .flatten()
                    .map(crate::shared::lexical_manifest::Manifest::new),
                lexical_current,
                views_manifest: views_current
                    .then(|| silver.cloned())
                    .flatten()
                    .map(|silver| {
                        crate::shared::views_manifest::Manifest::new(
                            build.clone(),
                            node.generation.clone(),
                            silver,
                        )
                    }),
                views_current,
                silver_revision: head.silver_revision.clone(),
                source_silver: head.source_silver.clone(),
                node_id,
                instance: head.instance.clone(),
                revision: head.revision,
                last_synced_at: head.last_synced_at.clone(),
                last_updated_at: head.last_updated_at.clone(),
                chats: i64::try_from(counts.chats).unwrap_or(i64::MAX),
                messages: i64::try_from(counts.messages).unwrap_or(i64::MAX),
            });
        }
        Ok(Freshness {
            baseline: None,
            activity: None,
            group_id: identity.group_id.clone(),
            unpublished_nodes: None,
            group_views: Some(Box::new(group_views)),
            nodes,
        })
    }

    pub async fn chat_page(
        &self,
        identity: &Identity,
        input: protocol::ChatPage,
    ) -> Result<protocol::HistoryWindow, AppError> {
        crate::shared::validation::valid_id(&input.node_id)?;
        if !self.nodes(&identity.group_id).contains(&input.node_id) {
            return Ok(protocol::HistoryWindow {
                chat: None,
                messages: Vec::new(),
            });
        }
        let node = history::node_identity(&identity.group_id, &input.node_id);
        self.history
            .page(&node, &input.chat_id, input.offset, input.limit)
            .await
    }

    /// Fail before streaming when shared silver is unreachable.
    pub async fn available(&self, identity: &Identity) -> Result<(), AppError> {
        self.head(identity).await.map(|_| ())
    }

    pub async fn view(
        &self,
        identity: &Identity,
        input: protocol::View,
    ) -> Result<protocol::HistoryWindow, AppError> {
        crate::shared::validation::valid_id(&input.node_id)?;
        // History access stays inside the caller's configured machine group.
        if !self.nodes(&identity.group_id).contains(&input.node_id) {
            return Ok(protocol::HistoryWindow {
                chat: None,
                messages: Vec::new(),
            });
        }
        let node = history::node_identity(&identity.group_id, &input.node_id);
        let projection = matches!(
            input.content,
            crate::storage::MessageContent::SearchProjection
        );
        self.history
            .view(&node, &input.id, input.context, projection)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::fan_out;
    use crate::AppError;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    /// Every future must run to the rendezvous point before any may proceed.
    /// Serialized execution would never reach the third arrival and time out.
    #[tokio::test]
    async fn fan_out_starts_every_node_before_any_finishes() {
        let started = Arc::new(AtomicUsize::new(0));
        let (release, _) = tokio::sync::broadcast::channel::<()>(4);
        let release = Arc::new(release);
        let work = {
            let started = Arc::clone(&started);
            let release = Arc::clone(&release);
            move |node: u64| {
                let started = Arc::clone(&started);
                let sender = Arc::clone(&release);
                let mut receiver = sender.subscribe();
                async move {
                    if started.fetch_add(1, Ordering::SeqCst) == 2 {
                        sender.send(()).expect("broadcast receiver");
                    }
                    receiver.recv().await.expect("fan-out rendezvous");
                    Ok::<_, AppError>(node * 10)
                }
            }
        };
        let output = tokio::time::timeout(Duration::from_secs(5), fan_out([1_u64, 2, 3], work))
            .await
            .expect("a slow node must not serialize the others")
            .expect("fan-out succeeds");
        assert_eq!(output, vec![10, 20, 30], "input order is preserved");
    }

    #[tokio::test]
    async fn fan_out_fails_on_an_unavailable_node_without_losing_others() {
        let output: Result<Vec<u64>, AppError> = fan_out([1_u64, 2, 3], |node| async move {
            if node == 2 {
                return Err(AppError::shared("node two is unavailable"));
            }
            Ok(node)
        })
        .await;
        let error = output.expect_err("an unavailable node must fail the group");
        assert!(error.error.message.contains("node two"));
    }
}

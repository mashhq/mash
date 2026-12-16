//! Certify derived search coverage only against the committed history revision.
use super::{Identity, Store};
use crate::AppError;
use crate::shared::activity::Progress;
use crate::views::qdrant::NodeViews;

impl Store {
    /// Whether this node's stored views cover the current head. Certification
    /// can complete successfully without claiming the head when a newer commit
    /// landed first, so the receipt must ask instead of assuming.
    pub async fn views_current(&self, identity: &Identity) -> Result<bool, AppError> {
        let head = self.head(identity).await?;
        if !head
            .as_ref()
            .and_then(|head| head.source_coverage.as_ref())
            .is_some_and(mash_ingest::certificate::Certificate::permits_views)
        {
            return Ok(false);
        }
        let state = head.as_ref().and_then(|head| head.history_state.as_ref());
        Ok(self
            .views
            .node_views(identity)
            .await?
            .is_some_and(|views| views.current(&self.views, identity, state)))
    }

    /// Current accepted source revision for this node; 0 before its first
    /// publication. Baseline batches rebase onto it so per-chat
    /// ordering, not node-level staleness, decides what applies.
    pub async fn head_revision(&self, identity: &Identity) -> Result<i64, AppError> {
        Ok(self.head(identity).await?.map_or(0, |head| head.revision))
    }

    pub async fn record_check_in(&self, identity: &Identity) -> Result<(), AppError> {
        self.history.check_in(identity).await
    }

    /// Record views as current only when every canonical chat has complete documents.
    pub async fn certify(
        &self,
        identity: &Identity,
        views: NodeViews,
        progress: &Progress,
    ) -> Result<(), AppError> {
        self.certify_inner(identity, views, progress, false).await
    }

    /// Certification for a bulk replay; the final state write is the barrier,
    /// then the group-wide graph threshold is restored once.
    pub async fn certify_bulk(
        &self,
        identity: &Identity,
        views: NodeViews,
        progress: &Progress,
    ) -> Result<(), AppError> {
        self.certify_inner(identity, views, progress, true).await
    }

    async fn certify_inner(
        &self,
        identity: &Identity,
        mut views: NodeViews,
        progress: &Progress,
        bulk: bool,
    ) -> Result<(), AppError> {
        // Every caller records the revision its chats were built from. Treat a
        // missing input as a bug rather than silently claiming the head: the
        // receipt would otherwise assert content it cannot prove.
        views
            .input
            .ok_or_else(|| AppError::internal("certification requires an input revision"))?;
        // Decide under the write lock, against the stored views and canonical history as
        // they are now: concurrent certifications (parallel baseline lanes)
        // each build only their own chats and may finish in any order.
        let write = self.views_write_guard(identity).await?;
        let latest = self.views.node_views(identity).await?;
        let fingerprints = self.history.fingerprints(identity).await?;
        let compatible = |candidate: &NodeViews| candidate.compatible(&self.views, identity);
        let mut views = match latest {
            // A newer certification is stored: never replace it, but add the
            // chats this one built that it lacks, so neither finishing order
            // loses coverage. An older one must not stamp its revision.
            Some(mut latest) if latest.input > views.input => {
                if compatible(&latest) && compatible(&views) {
                    latest
                        .projections
                        .merge_matching(&views.projections, &fingerprints);
                }
                latest
            }
            // Chats an earlier certification recorded count when built with
            // this recipe for the same content; a recipe change resets the
            // stored views, so its stale chats never do.
            Some(latest) => {
                if compatible(&latest) {
                    views
                        .projections
                        .merge_matching(&latest.projections, &fingerprints);
                }
                views
            }
            None => views,
        };
        let current = fingerprints
            .iter()
            .map(|(id, fingerprint)| (id.clone(), fingerprint.clone()))
            .collect();
        views.projections.retain_matching(&current);
        let head = self.head(identity).await?;
        let synced = views.projections.chats().count() == fingerprints.len();
        // A certification that finishes after a newer commit wrote every chat
        // of its own revision, but not of the head. Stamping the head would make
        // searches serve older chats as current, so it only claims the revision
        // it was built from.
        let current = head.as_ref().is_some_and(|head| {
            Some(head.revision) == views.input
                && head
                    .source_coverage
                    .as_ref()
                    .is_some_and(mash_ingest::certificate::Certificate::permits_views)
        });
        views.certified = synced && current && views.projections.complete();
        // Claim a history revision only when these views cover every chat of
        // it (`synced`) and were built from it (`current`); either alone lets
        // a partial rebuild, such as one after a recipe change, pass as current.
        views.history = (synced && current)
            .then(|| head.and_then(|head| head.history_state))
            .flatten();
        self.views.put_node_views(identity, &views).await?;
        drop(write);
        if bulk {
            self.views.end_bulk(identity).await?;
        }
        progress.phase(
            crate::shared::activity::Phase::CheckingSearch,
            crate::shared::activity::Unit::Records,
        );
        self.views.settle(identity).await
    }
}

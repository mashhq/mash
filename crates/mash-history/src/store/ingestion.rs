use super::{Identity, Store};
use crate::views::{
    materialize::Writer,
    qdrant::{NodeViews, ProjectionEvidence},
};
use crate::{AppError, history::ReceiptOrigin, shared::activity::Progress};
use mash_ingest::{
    certificate::{Certificate, Completeness},
    ingestion::{Command, Receipt, Upload},
};
use tracing::Instrument as _;

#[cfg(any(test, feature = "test-support"))]
mod overlap;

impl Store {
    /// A replayed command reuses its durable receipt and repairs any unfinished
    /// search work. The node lock spans the canonical commit and index writes.
    #[tracing::instrument(name = "service_ingestion", skip_all, fields(command = upload.command.kind()))]
    pub async fn ingest(&self, identity: &Identity, upload: &Upload) -> Result<Receipt, AppError> {
        #[cfg(any(test, feature = "test-support"))]
        let overlap =
            self.overlapping_publication.is_some() && overlap::can_overlap(&upload.command);
        #[cfg(any(test, feature = "test-support"))]
        let _publication = if overlap {
            None
        } else {
            self.publication_fence().await
        };
        let node = self
            .lock(identity)
            .instrument(tracing::info_span!("ingestion_node_lock"))
            .await?;
        self.views
            .views_configuration(identity)
            .instrument(tracing::info_span!("ingestion_view_configuration"))
            .await?;
        let before = self
            .head_revision(identity)
            .instrument(tracing::info_span!("ingestion_head_before"))
            .await?;
        let (receipt, origin) = self.history.ingest_with_origin(identity, upload).await?;
        let head = self
            .head(identity)
            .instrument(tracing::info_span!("ingestion_head_after"))
            .await?;
        let revision = head.as_ref().map_or(0, |head| head.revision);
        if revision != before {
            self.events.announce_all(identity, revision, false);
        }
        let coverage = head.as_ref().and_then(|head| head.source_coverage.as_ref());
        #[cfg(any(test, feature = "test-support"))]
        if overlap {
            if coverage.is_some_and(|source| source.completeness == Completeness::Pending) {
                if revision != before || origin == ReceiptOrigin::Replayed {
                    self.start_overlapping_publication(identity);
                }
                return Ok(receipt);
            }
            // Outside a pending scan the acknowledgement still waits for search.
            // Acquire the publication fence before reacquiring the machine lock.
            drop(node);
            let _publication = self.publication_fence().await;
            let _node = self.lock(identity).await?;
            if !self.views_current(identity).await? {
                self.refresh_search(identity).await?;
            }
            return Ok(receipt);
        }
        let _node = node;
        // Opening a scan, staging data and observing unchanged sources leave
        // the projection input alone. The pending head gates search readiness.
        // Replays still repair a prior publication that may have failed after commit.
        if origin == ReceiptOrigin::Accepted
            && revision == before
            && coverage.is_some_and(|source| source.completeness == Completeness::Pending)
            && matches!(
                upload.command,
                Command::StartScan { .. }
                    | Command::ObserveSource { .. }
                    | Command::ObserveSources { .. }
                    | Command::BeginSource { .. }
                    | Command::AppendMessages { .. }
                    | Command::AppendAttachment { .. }
                    | Command::AppendLineage { .. }
            )
        {
            return Ok(receipt);
        }
        // An explicitly completed empty scan has revision zero and still
        // needs a certified empty search index.
        let initialized = revision > 0 || coverage.is_some_and(Certificate::permits_views);
        if initialized
            && !self
                .views_current(identity)
                .instrument(tracing::info_span!("ingestion_views_current"))
                .await?
        {
            self.refresh_search(identity).await?;
        }
        Ok(receipt)
    }

    pub(super) async fn refresh_search(&self, identity: &Identity) -> Result<(), AppError> {
        self.refresh_search_projection::<false>(identity).await
    }

    #[tracing::instrument(name = "refresh_search_projection", skip_all, fields(overlap = OVERLAP))]
    async fn refresh_search_projection<const OVERLAP: bool>(
        &self,
        identity: &Identity,
    ) -> Result<(), AppError> {
        #[cfg(any(test, feature = "test-support"))]
        if self.views_interruption {
            return Err(AppError::internal("injected views certification failure"));
        }
        let (fingerprints, revision) = self.publication_snapshot::<OVERLAP>(identity).await?;
        let mut views = self
            .compatible_views(identity)
            .await?
            .unwrap_or_else(|| NodeViews::empty(&self.views, identity));
        views.history = None;
        views.certified = false;
        if OVERLAP {
            // After a point changes or is deleted, its old evidence cannot be
            // reused even if a concurrent edit restores the old fingerprint.
            views.projections.retain_matching(&fingerprints);
        }
        {
            let _write = self.views_write_guard(identity).await?;
            self.views.put_node_views(identity, &views).await?;
        }
        self.views
            .retain_node_chats(identity, fingerprints.keys().cloned().collect())
            .await?;
        let dirty = fingerprints
            .iter()
            .filter(|(id, fingerprint)| {
                views
                    .projections
                    .get(id)
                    .is_none_or(|entry| entry.fingerprint != **fingerprint || !entry.complete)
            })
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        let mut writer = Writer::new(&self.views, identity, self.models.as_deref())
            .with_execution(self.embeddings.clone())
            .keeping_words_without_inference();
        for id in dirty {
            let chats = self
                .publication_chat::<OVERLAP>(identity, &id, &fingerprints[&id])
                .await?;
            if chats.is_empty() {
                continue;
            }
            let retained = chats[0]
                .1
                .iter()
                .filter(|message| !message.projection.is_empty())
                .map(|message| message.id.clone())
                .collect();
            let results = writer.write_chats(&chats).await?;
            self.views.retain_documents(identity, &id, retained).await?;
            let build = results
                .iter()
                .find(|(chat, _)| chat == &id)
                .map(|(_, build)| build)
                .ok_or_else(|| AppError::internal("search materializer omitted chat"))?;
            views.projections.insert(
                id.clone(),
                ProjectionEvidence {
                    fingerprint: fingerprints[&id].clone(),
                    embeddings: build.embeddings,
                    complete: build.complete,
                },
            );
        }
        writer.finish().await?;
        #[cfg(any(test, feature = "test-support"))]
        if self
            .views_partial_interruption
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(AppError::internal(
                "injected views failure after document writes",
            ));
        }
        views.input = Some(revision);
        self.certify(identity, views, &Progress::default()).await
    }

    async fn publication_snapshot<const OVERLAP: bool>(
        &self,
        identity: &Identity,
    ) -> Result<(std::collections::BTreeMap<String, String>, i64), AppError> {
        #[cfg(any(test, feature = "test-support"))]
        if OVERLAP {
            return self.history.publication_snapshot(identity).await;
        }
        Ok((
            self.history.fingerprints(identity).await?,
            self.head_revision(identity).await?,
        ))
    }

    async fn publication_chat<const OVERLAP: bool>(
        &self,
        identity: &Identity,
        id: &String,
        _fingerprint: &str,
    ) -> Result<
        Vec<(
            crate::views::documents::ChatRecord,
            Vec<crate::views::documents::SearchMessage>,
        )>,
        AppError,
    > {
        #[cfg(any(test, feature = "test-support"))]
        if OVERLAP {
            return Ok(self
                .history
                .publication_chat(identity, id, _fingerprint)
                .await?
                .into_iter()
                .collect());
        }
        self.read_chat_window(identity, std::slice::from_ref(id))
            .await
    }
}

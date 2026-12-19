use super::{Identity, Store};
use crate::views::{
    materialize::Writer,
    qdrant::{NodeViews, ProjectionEvidence},
};
use crate::{AppError, shared::activity::Progress};
use mash_ingest::ingestion::{Receipt, Upload};
use tracing::Instrument as _;

impl Store {
    /// A replayed command reuses its durable receipt and repairs any unfinished
    /// search work. The node lock spans the canonical commit and index writes.
    #[tracing::instrument(name = "service_ingestion", skip_all, fields(command = upload.command.kind()))]
    pub async fn ingest(&self, identity: &Identity, upload: &Upload) -> Result<Receipt, AppError> {
        let _node = self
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
        let receipt = self.history.ingest(identity, upload).await?;
        let revision = self
            .head_revision(identity)
            .instrument(tracing::info_span!("ingestion_head_after"))
            .await?;
        if revision != before {
            self.events.announce_all(identity, revision, false);
        }
        // An explicitly completed empty scan has revision zero and still
        // needs a certified empty search index.
        let initialized = revision > 0
            || self
                .head(identity)
                .instrument(tracing::info_span!("ingestion_initial_coverage"))
                .await?
                .and_then(|head| head.source_coverage)
                .is_some_and(|source| source.permits_views());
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

    #[tracing::instrument(name = "refresh_search_projection", skip_all)]
    pub(super) async fn refresh_search(&self, identity: &Identity) -> Result<(), AppError> {
        #[cfg(any(test, feature = "test-support"))]
        if self.views_interruption {
            return Err(AppError::internal("injected views certification failure"));
        }
        let fingerprints = self.history.fingerprints(identity).await?;
        let revision = self.head_revision(identity).await?;
        let mut views = self
            .compatible_views(identity)
            .await?
            .unwrap_or_else(|| NodeViews::empty(&self.views, identity));
        views.history = None;
        views.certified = false;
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
                .read_chat_window(identity, std::slice::from_ref(&id))
                .await?;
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
}

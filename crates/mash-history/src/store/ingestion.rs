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

const REFRESH_CHAT_WINDOW: usize = 8;

impl Store {
    /// A replayed command reuses its durable receipt and repairs any unfinished
    /// search work. The node lock spans the canonical commit and index writes.
    #[tracing::instrument(name = "service_ingestion", skip_all, fields(command = upload.command.kind()))]
    pub async fn ingest(&self, identity: &Identity, upload: &Upload) -> Result<Receipt, AppError> {
        self.ingest_batch(identity, std::slice::from_ref(upload))
            .await?
            .pop()
            .ok_or_else(|| AppError::internal("missing ingestion receipt"))
    }

    #[tracing::instrument(name = "service_ingestion_batch", skip_all, fields(
        commands = uploads.len(),
        source_commits = uploads.iter().filter(|upload| matches!(upload.command, Command::CommitSource { .. })).count(),
    ))]
    pub async fn ingest_batch(
        &self,
        identity: &Identity,
        uploads: &[Upload],
    ) -> Result<Vec<Receipt>, AppError> {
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
        let receipts = self.history.ingest_group(identity, uploads).await?;
        let head = self
            .head(identity)
            .instrument(tracing::info_span!("ingestion_head_after"))
            .await?;
        let revision = head.as_ref().map_or(0, |head| head.revision);
        if revision != before {
            self.events.announce_all(identity, revision, false);
        }
        let coverage = head.as_ref().and_then(|head| head.source_coverage.as_ref());
        // Opening a scan, staging data and observing unchanged sources leave
        // the projection input alone. The pending head gates search readiness.
        // Replays still repair a prior publication that may have failed after commit.
        let stage_only = revision == before
            && coverage.is_some_and(|source| source.completeness == Completeness::Pending)
            && uploads.iter().zip(&receipts).all(|(upload, (_, origin))| {
                *origin == ReceiptOrigin::Accepted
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
            });
        // An explicitly completed empty scan has revision zero and still
        // needs a certified empty search index.
        let initialized = revision > 0 || coverage.is_some_and(Certificate::permits_views);
        if !stage_only
            && initialized
            && !self
                .views_current(identity)
                .instrument(tracing::info_span!("ingestion_views_current"))
                .await?
        {
            self.refresh_search(identity).await?;
        }
        Ok(receipts.into_iter().map(|(receipt, _)| receipt).collect())
    }

    #[tracing::instrument(name = "refresh_search_projection", skip_all)]
    pub(super) async fn refresh_search(&self, identity: &Identity) -> Result<(), AppError> {
        #[cfg(any(test, feature = "test-support"))]
        if self.views_interruption {
            return Err(AppError::internal("injected views certification failure"));
        }
        let (fingerprints, revision) = async {
            let fingerprints = self.history.fingerprints(identity).await?;
            let revision = self.head_revision(identity).await?;
            Ok::<_, AppError>((fingerprints, revision))
        }
        .instrument(tracing::info_span!("refresh_search_fingerprints"))
        .await?;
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
        let materialize_window =
            if matches!(self.embeddings, crate::config::Embeddings::Remote { .. }) {
                REFRESH_CHAT_WINDOW
            } else {
                // Keep the existing inference batch boundaries for local models.
                1
            };
        let mut pending = dirty.as_slice();
        while !pending.is_empty() {
            let candidates = &pending[..pending.len().min(REFRESH_CHAT_WINDOW)];
            let chats = self
                .history
                .search_chat_window(identity, candidates)
                .instrument(tracing::info_span!(
                    "refresh_search_read_chats",
                    chats = candidates.len()
                ))
                .await?;
            pending = &pending[chats.len()..];
            for window in chats.chunks(materialize_window) {
                let results = self
                    .embedding_cache
                    .scope(writer.write_chats(window).instrument(tracing::info_span!(
                        "refresh_search_materialize_chats",
                        chats = window.len()
                    )))
                    .await?;
                for (id, build) in results {
                    let fingerprint = fingerprints[&id].clone();
                    views.projections.insert(
                        id,
                        ProjectionEvidence {
                            fingerprint,
                            embeddings: build.embeddings,
                            complete: build.complete,
                        },
                    );
                }
            }
            let retained = chats.into_iter().map(|(chat, messages)| {
                let anchors = messages
                    .into_iter()
                    .filter(|message| !message.projection.is_empty())
                    .map(|message| message.id)
                    .collect();
                (chat.id, anchors)
            });
            self.views
                .retain_documents(identity, retained)
                .instrument(tracing::info_span!("refresh_search_retain_documents"))
                .await?;
        }
        writer
            .finish()
            .instrument(tracing::info_span!("refresh_search_finish_documents"))
            .await?;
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
        self.certify(identity, views, &Progress::default())
            .instrument(tracing::info_span!("refresh_search_certify"))
            .await
    }
}

//! Disposable-service experiment. The ordinary ingestion route retains its
//! synchronous receipts and publication ordering.
use super::{AppError, Command, Identity, Store};
use std::sync::Arc;
use tokio::sync::OwnedMutexGuard;

pub(super) fn can_overlap(command: &Command) -> bool {
    matches!(
        command,
        Command::ObserveSource { .. }
            | Command::ObserveSources { .. }
            | Command::BeginSource { .. }
            | Command::AppendMessages { .. }
            | Command::AppendAttachment { .. }
            | Command::AppendLineage { .. }
            | Command::CommitSource { .. }
    )
}

impl Store {
    /// Use one publication slot for the isolated integration fixture.
    #[must_use]
    pub fn with_overlapping_ingestion_for_test(mut self) -> Self {
        self.overlapping_publication = Some(Arc::default());
        self
    }

    pub(in crate::store) async fn publication_fence(&self) -> Option<OwnedMutexGuard<()>> {
        Some(
            self.overlapping_publication
                .as_ref()?
                .clone()
                .lock_owned()
                .await,
        )
    }

    pub(super) fn start_overlapping_publication(&self, identity: &Identity) {
        let Some(slot) = &self.overlapping_publication else {
            return;
        };
        // The caller holds the machine lock. Try the slot without waiting so
        // the worker can acquire the machine lock afterwards to read history.
        let Ok(slot) = slot.clone().try_lock_owned() else {
            return;
        };
        let store = self.clone();
        let identity = identity.clone();
        tokio::spawn(async move {
            let _slot = slot;
            if let Err(AppError { error, .. }) =
                store.refresh_search_projection::<true>(&identity).await
            {
                tracing::warn!(kind = ?error.kind, "background test publication failed");
            }
        });
    }
}

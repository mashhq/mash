//! Lifecycle for whole-machine service search rebuilds.
//!
//! Replay stages documents without waiting. The caller's merged certification
//! restores the collection threshold and settles under the group replay lock.
//! A failed replay also restores the threshold.
use super::materialize::Writer;
use super::qdrant::{NodeViews, Store};
use super::scope::Scope;
use super::shared::Build;
use crate::AppError;
use std::future::Future;
use std::path::Path;

/// A begun bulk views write. Dropping it does not restore the threshold;
/// callers use [`BulkViews::run`] for the normal lifecycle.
pub struct BulkViews<'a> {
    store: &'a Store,
    scope: &'a Scope,
}

impl<'a> BulkViews<'a> {
    /// Defer graph construction for the whole node write.
    pub async fn begin(store: &'a Store, scope: &'a Scope) -> Result<Self, AppError> {
        store.begin_bulk(scope).await?;
        Ok(Self { store, scope })
    }

    /// Persist stale certification before any document mutation, including
    /// deletions.
    pub async fn invalidate(&self, node: &NodeViews) -> Result<(), AppError> {
        self.store.put_node_views_unwaited(self.scope, node).await
    }

    /// Remove every document before a whole-node replay.
    pub async fn delete_documents(&self) -> Result<(), AppError> {
        self.store.delete_node_documents_unwaited(self.scope).await
    }

    /// Stage documents without awaiting each batch. The caller supplies the
    /// barrier through certification.
    pub fn writer<'b>(&'b self, models: &'b Path) -> Writer<'b> {
        Writer::new(self.store, self.scope, Some(models)).with_bulk()
    }

    /// Send the last staged batch and return the materialization summary.
    pub async fn finish(&self, writer: Writer<'_>) -> Result<Build, AppError> {
        writer.finish().await
    }

    /// Run staging and caller-owned certification, restoring the threshold
    /// if either fails while preserving the original failure.
    pub async fn run<T, F, Fut>(&self, work: F) -> Result<T, AppError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, AppError>>,
    {
        match work().await {
            Ok(value) => Ok(value),
            Err(error) => {
                let _ = self.store.end_bulk(self.scope).await;
                Err(error)
            }
        }
    }
}

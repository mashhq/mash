//! Serialize this MCP process's mutations before sending them to the service.
use crate::Mash;
use mash_app::core::{self, Operation};
use mash_model::ErrorKind;

/// The maximum wait for this process's mutation gate.
pub(crate) const RECORD_PATIENCE: std::time::Duration = std::time::Duration::from_secs(45);

impl Mash {
    /// `record` waits up to `patience` for the MCP gate and stops waiting if
    /// the request is cancelled. The runtime check follows admission, so a
    /// runtime superseded during the wait still refuses the write.
    pub(crate) async fn record_within(
        &self,
        input: crate::records::Mutation,
        patience: std::time::Duration,
        cancelled: impl std::future::Future<Output = ()>,
    ) -> Result<core::Response, crate::AppError> {
        let deadline = tokio::time::Instant::now() + patience;
        tokio::pin!(cancelled);
        let _guard = tokio::select! {
            guard = tokio::time::timeout_at(deadline, self.gate.lock()) => {
                guard.map_err(|_| crate::AppError::new(6, ErrorKind::IndexBusy, "another mutation is still running; retry with the same operation_id", true))?
            }
            () = &mut cancelled => return Err(crate::AppError::new(6, ErrorKind::IndexBusy, "cancelled while waiting for mutation admission", true)),
        };
        self.ensure_current().await?;
        self.dispatch(Operation::RecordMutation(input)).await
    }
}

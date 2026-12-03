use super::{AppError, Identity, SilverStore};
use mash_storage::analytics::{Selection, Snapshot};

impl SilverStore {
    /// Read canonical analytical data without schema initialization or writes.
    pub fn analytics(&self, identity: &Identity) -> Result<Snapshot, AppError> {
        mash_storage::analytics::snapshot(
            &self.path(identity),
            &identity.node_id,
            crate::redaction::Policy::ON,
        )
    }

    pub fn analytics_selected(
        &self,
        identity: &Identity,
        selection: &Selection,
    ) -> Result<Snapshot, AppError> {
        mash_storage::analytics::snapshot_selected(
            &self.path(identity),
            &identity.node_id,
            crate::redaction::Policy::ON,
            selection,
        )
    }
}

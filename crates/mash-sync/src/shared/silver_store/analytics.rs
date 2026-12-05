use super::{AppError, Identity, SilverStore};
use mash_storage::analytics::{Selection, Snapshot};

impl SilverStore {
    pub fn analytics_planned(
        &self,
        identity: &Identity,
        plan: &mash_storage::analytics::ReadPlan,
    ) -> Result<Snapshot, AppError> {
        mash_storage::analytics::snapshot_planned(
            &self.path(identity),
            &identity.node_id,
            crate::redaction::Policy::ON,
            plan,
        )
    }

    pub fn analytics_scoped(
        &self,
        identity: &Identity,
        scope: &mash_storage::analytics::SnapshotScope,
    ) -> Result<Snapshot, AppError> {
        mash_storage::analytics::snapshot_scoped(
            &self.path(identity),
            &identity.node_id,
            crate::redaction::Policy::ON,
            scope,
        )
    }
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

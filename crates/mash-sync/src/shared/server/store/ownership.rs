//! A shared server names itself as the owner of each group's Qdrant views, so
//! `mash qdrant prune` on the same Qdrant never takes them for leftovers.
use crate::AppError;
use crate::views::qdrant::{self as qdrant_index, ownership::Owner};

/// One service process owns the history database and its search index. This
/// lock covers the configured service data directory across process lifetimes.
pub(super) fn claim(root: &std::path::Path) -> Result<mash_model::file_lock::FileLock, AppError> {
    std::fs::create_dir_all(root).map_err(AppError::io)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join("serve.lock"))
        .map_err(AppError::io)?;
    mash_model::file_lock::FileLock::try_exclusive(file)
        .map_err(AppError::io)?
        .ok_or_else(|| AppError::configuration("another Mash server is using this data_dir"))
}

/// Mark every group this server keeps. Only a server that may write its views
/// does so; a read-only start leaves Qdrant untouched.
pub(super) async fn mark(
    views: &qdrant_index::Store,
    groups: &[String],
    writable: bool,
) -> Result<(), AppError> {
    if !writable {
        return Ok(());
    }
    let host = qdrant_index::ownership::host_name();
    for group in groups {
        views
            .record_owner(group, &Owner::server(group, host.clone()))
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn server_owner_lock_prevents_concurrent_service_and_releases_on_drop() {
        let directory = tempfile::tempdir().unwrap();
        let owner = super::claim(directory.path()).unwrap();
        assert!(super::claim(directory.path()).is_err());
        drop(owner);
        assert!(super::claim(directory.path()).is_ok());
    }
}

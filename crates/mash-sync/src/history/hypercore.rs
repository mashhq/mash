//! Installed database capabilities required before applying history migrations.
use super::{AppError, PgPool, database};

pub(super) async fn check(pool: &PgPool) -> Result<(), AppError> {
    let version: Option<String> = sqlx::query_scalar(
        "SELECT extversion FROM pg_catalog.pg_extension WHERE extname='timescaledb'",
    )
    .fetch_optional(pool)
    .await
    .map_err(database)?;
    let Some(version) = version else {
        return Err(AppError::configuration(
            "history database requires TimescaleDB. Ask its administrator to install and enable the timescaledb extension before starting Mash",
        ));
    };
    // 2.32.2 fixes snapshot races and polymorphic vectorized aggregates used by
    // analytical reads. Later compatible releases can retain this API contract.
    if !supported_version(&version) {
        return Err(AppError::configuration(
            "history database requires TimescaleDB 2.32.2 or newer. Ask its administrator to upgrade the timescaledb extension",
        ));
    }
    Ok(())
}

fn supported_version(version: &str) -> bool {
    let mut parts = version.split('.');
    let major = parts.next().and_then(|part| part.parse::<u32>().ok());
    let minor = parts.next().and_then(|part| part.parse::<u32>().ok());
    let patch = parts.next().and_then(|part| part.parse::<u32>().ok());
    matches!((major, minor, patch), (Some(major), Some(minor), Some(patch))
        if parts.next().is_none() && (major, minor, patch) >= (2, 32, 2))
}

#[cfg(test)]
mod tests {
    use super::supported_version;

    #[test]
    fn hypercore_version_requires_snapshot_and_aggregate_fixes() {
        for version in ["2.32.2", "2.32.3", "2.33.0", "3.0.0"] {
            assert!(supported_version(version), "{version}");
        }
        for version in ["2.32.1", "2.31.9", "2.32", "2.32.2.1", "2.33.0-dev", ""] {
            assert!(!supported_version(version), "{version}");
        }
    }
}

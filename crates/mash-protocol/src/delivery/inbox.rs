//! Read-only local status reports left by exporter scans. Reports never
//! leave this machine; the dashboard status page reads them from the
//! queue directory. Nothing writes new reports since the file-based
//! inbox was removed, but reports already on disk stay readable.
use crate::AppError;
use mash_ingest::interchange::Report;
use mash_model::platform::durable;
use std::path::Path;

/// A read-only local status read. Reports never leave this machine.
pub fn inspect(queue: &Path) -> Result<Vec<Report>, AppError> {
    let directory = queue.join("inbox-reports");
    let entries = match std::fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(AppError::io(error)),
    };
    let mut reports = Vec::new();
    for entry in entries {
        let entry = entry.map_err(AppError::io)?;
        let name = entry.file_name();
        let Some(name) = name.to_str().and_then(|value| value.strip_suffix(".json")) else {
            continue;
        };
        if !mash_model::provider::valid_exporter(name) {
            continue;
        }
        if reports.len() == mash_ingest::interchange::format::MAX_EXPORTERS {
            return Err(AppError::usage("too many inbox reports"));
        }
        let bytes = durable::read(&entry.path(), 64 * 1024).map_err(AppError::io)?;
        let report: Report = serde_json::from_slice(&bytes)
            .map_err(|_| AppError::database_data("invalid inbox report"))?;
        if report.exporter != name || report.problems.len() > 32 {
            return Err(AppError::database_data(
                "invalid inbox report namespace or size",
            ));
        }
        reports.push(report);
    }
    reports.sort_by(|left, right| left.exporter.cmp(&right.exporter));
    Ok(reports)
}

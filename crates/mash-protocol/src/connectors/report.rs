//! Last observed connector activity, kept on the machine that reads the source.
use crate::AppError;
use mash_model::{platform::durable, provider::valid_exporter};
use std::path::{Path, PathBuf};

#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConnectorScanReport")]
pub struct Report {
    pub checked_at: i64,
    pub last_read_at: Option<i64>,
    pub scan: Scan,
}

#[derive(Debug, serde::Deserialize, serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ConnectorScanState")]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Scan {
    Complete,
    Incomplete,
    Failed { reason: String },
}

fn path(directory: &Path, id: &str) -> Result<PathBuf, AppError> {
    if !valid_exporter(id) {
        return Err(AppError::configuration("invalid connector ID"));
    }
    Ok(directory.join(format!("connector-{id}.json")))
}

pub fn inspect(directory: &Path, id: &str) -> Result<Option<Report>, AppError> {
    let file = path(directory, id)?;
    let bytes = match durable::read(&file, 8 * 1024) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(AppError::io(error)),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| AppError::configuration("invalid connector report"))
}

pub(crate) fn record(directory: &Path, id: &str, scan: Scan, read: bool) -> Result<(), AppError> {
    let checked_at = jiff::Timestamp::now().as_second();
    let last_read_at = if read {
        Some(checked_at)
    } else {
        inspect(directory, id)
            .ok()
            .flatten()
            .and_then(|report| report.last_read_at)
    };
    let report = Report {
        checked_at,
        last_read_at,
        scan,
    };
    let bytes = serde_json::to_vec(&report)
        .map_err(|_| AppError::internal("could not encode connector report"))?;
    durable::replace(&path(directory, id)?, &bytes).map_err(AppError::io)
}

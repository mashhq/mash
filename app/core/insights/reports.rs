//! Saved report definitions share the query engine's versioned contract.
#[cfg(test)]
use super::Chart;
pub use mash_protocol::insights::reports::*;
#[path = "report_runtime.rs"]
mod runtime;
pub(super) use runtime::run;

pub(super) fn directory(configuration: &crate::config::ResolvedConfig) -> std::path::PathBuf {
    let target = configuration
        .shared
        .as_ref()
        .map(|server| (&server.api_url, &server.group_id));
    let identity = format!("{target:?}");
    let mut directory = configuration.path.as_os_str().to_owned();
    directory.push(".insights-reports");
    std::path::PathBuf::from(directory).join(blake3::hash(identity.as_bytes()).to_hex().as_str())
}

#[cfg(test)]
#[path = "report_preservation_tests.rs"]
mod preservation_tests;

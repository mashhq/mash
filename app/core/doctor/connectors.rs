//! History connectors: control state and the last observed scan, from the
//! status inspection doctor already runs.
use super::{Check, Finding, State};

/// One finding per history connector, from the control state and the last
/// scan report `status` already collected. Doctor is the operator surface
/// that names a failed connector and the command that repairs it; the
/// dashboard shows the same state but nothing else in the CLI did.
pub(super) fn findings(
    statuses: &[super::inspection::connectors::ConnectorStatus],
) -> Vec<Finding> {
    use mash_protocol::connectors::report::Scan;
    let mut findings = Vec::new();
    if statuses.iter().any(|status| status.control.is_none()) {
        findings.push(Finding::found(
            Check::Connectors,
            State::Warning,
            "Connector controls could not be read; per-connector state may be stale.",
        ));
    }
    for status in statuses {
        let id = &status.id;
        if let Some(error) = &status.package_error {
            findings.push(
                Finding::found(
                    Check::Connectors,
                    State::Problem,
                    format!("{id}: the connector package cannot be loaded."),
                )
                .cause(error.clone())
                .repair(format!(
                    "Update or replace the connector package for {id} (for an installed package: `mash connectors update {id} <package>`), then run `mash index`."
                )),
            );
            continue;
        }
        let Some(control) = status.control else {
            continue;
        };
        if !control.enabled {
            findings.push(Finding::ok(
                Check::Connectors,
                format!(
                    "{id}: connector is disabled (generation {}); its indexed history is retained.",
                    control.generation
                ),
            ));
            continue;
        }
        if let Some(error) = &status.report_error {
            findings.push(
                Finding::found(
                    Check::Connectors,
                    State::Warning,
                    format!("{id}: the last connector scan report could not be read."),
                )
                .cause(error.clone()),
            );
            continue;
        }
        match &status.report {
            None => findings.push(Finding::ok(
                Check::Connectors,
                format!(
                    "{id}: connector is enabled (generation {}); waiting for its first scan.",
                    control.generation
                ),
            )),
            Some(report) => match &report.scan {
                Scan::Failed { reason } => {
                    let finding = Finding::found(
                        Check::Connectors,
                        State::Warning,
                        format!("{id}: the last connector scan failed."),
                    )
                    .cause(match report.last_read_at {
                        Some(read) => format!(
                            "{reason} Last successful source read {}.",
                            at(read)
                        ),
                        None => reason.clone(),
                    })
                    .repair(format!("mash connectors restart {id}"));
                    findings.push(finding);
                }
                Scan::Incomplete => findings.push(
                    Finding::found(
                        Check::Connectors,
                        State::Warning,
                        format!("{id}: the last connector scan was incomplete."),
                    )
                    .repair("mash index"),
                ),
                Scan::Complete => findings.push(Finding::ok(
                    Check::Connectors,
                    format!(
                        "{id}: connector is enabled (generation {}); last scan completed {}; last successful source read {}.",
                        control.generation,
                        at(report.checked_at),
                        report.last_read_at.map_or_else(|| "never".to_owned(), at),
                    ),
                )),
            },
        }
    }
    findings
}

fn at(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .map_or_else(|_| seconds.to_string(), |time| time.to_string())
}

//! Private local reports for exporter authors and the dashboard's status page.
use crate::AppError;
#[cfg(test)]
use mash_ingest::HistorySource;
use mash_ingest::inbox::{Problem, Report};
use mash_model::platform::durable;
use std::{collections::BTreeMap, path::Path};

#[derive(Default)]
pub(super) struct Reports(BTreeMap<String, Report>);

#[cfg(test)]
fn name(source: &HistorySource) -> Option<&str> {
    source
        .identity
        .path
        .parent()?
        .file_name()?
        .to_str()
        .filter(|value| mash_model::provider::valid_exporter(value))
}

impl Reports {
    pub(super) async fn finish(
        self,
        queue: super::Queue,
        prune: bool,
    ) -> Result<super::Queue, AppError> {
        if self.0.is_empty() && !prune {
            return Ok(queue);
        }
        crate::blocking(move || {
            self.save(&queue.directory, prune)?;
            Ok(queue)
        })
        .await
    }
    #[cfg(test)]
    pub(super) fn observe(&mut self, source: &HistorySource, error: Option<String>) {
        let Some(name) = name(source) else { return };
        let file = source
            .identity
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        self.observe_file(name, &file, error);
    }

    pub(super) fn observe_file(&mut self, name: &str, file: &str, error: Option<String>) {
        let report = self.0.entry(name.to_owned()).or_insert_with(|| Report {
            exporter: name.to_owned(),
            ..Report::default()
        });
        report.files += 1;
        if let Some(reason) = error {
            report.rejected += 1;
            if report.problems.len() < 32 {
                report.problems.push(Problem {
                    file: file.chars().take(256).collect(),
                    reason: reason.chars().take(1024).collect(),
                });
            } else {
                report.omitted_problems += 1;
            }
        }
    }

    pub(super) fn save(self, queue: &Path, prune: bool) -> Result<(), AppError> {
        let directory = queue.join("inbox-reports");
        if prune {
            for previous in inspect(queue)? {
                if !self.0.contains_key(&previous.exporter) {
                    durable::remove_file(&directory.join(format!("{}.json", previous.exporter)))
                        .map_err(AppError::io)?;
                }
            }
        }
        durable::directory(&directory).map_err(AppError::io)?;
        let now = jiff::Timestamp::now().as_second();
        for (name, mut report) in self.0 {
            report.checked_at = now;
            let bytes = loop {
                let bytes = serde_json::to_vec(&report)
                    .map_err(|_| AppError::internal("could not encode an inbox report"))?;
                if bytes.len() <= 64 * 1024 {
                    break bytes;
                }
                if report.problems.pop().is_none() {
                    return Err(AppError::internal(
                        "inbox report metadata exceeds its limit",
                    ));
                }
                report.omitted_problems += 1;
            };
            durable::replace(&directory.join(format!("{name}.json")), &bytes)
                .map_err(AppError::io)?;
        }
        Ok(())
    }
}

/// A malformed exporter file retains its previous contribution while other
/// exporters continue. Source changes and I/O failures keep their normal retry/error handling.
#[cfg(test)]
pub(super) fn diagnose(
    result: Result<mash_ingest::ParsedFile, AppError>,
    provider: crate::provider::Provider,
    source: &HistorySource,
) -> Result<(mash_ingest::ParsedFile, Option<String>), AppError> {
    match result {
        Ok(parsed) => Ok((parsed, None)),
        Err(error)
            if provider == crate::provider::Provider::Custom
                && error.error.kind == crate::ErrorKind::Usage =>
        {
            Ok((
                mash_ingest::ParsedFile {
                    chat: None,
                    malformed_records: 0,
                    first_record_issue: Some(mash_ingest::diagnostics::RecordIssue::unsupported(
                        provider,
                        &source.identity.path,
                    )),
                },
                Some(error.error.message),
            ))
        }
        Err(error) => Err(error),
    }
}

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
        if reports.len() == mash_ingest::inbox::format::MAX_EXPORTERS {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_exporter_files_clear_old_errors_only_after_complete_discovery() {
        let directory = tempfile::tempdir().unwrap();
        let mut reports = Reports::default();
        reports.observe(
            &HistorySource::file(directory.path().join("reference/bad.json")),
            Some("incomplete".into()),
        );
        reports.save(directory.path(), true).unwrap();
        assert_eq!(inspect(directory.path()).unwrap()[0].rejected, 1);
        Reports::default().save(directory.path(), false).unwrap();
        assert_eq!(inspect(directory.path()).unwrap()[0].rejected, 1);
        Reports::default().save(directory.path(), true).unwrap();
        assert!(inspect(directory.path()).unwrap().is_empty());
    }
}

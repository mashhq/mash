//! Background section attempts. Polling reads receipts and never starts work.
use crate::{AppError, Dash};
use mash_app::core::insights::documents::{PreparedDocument, ReportSectionKind};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
#[schemars(rename = "ReportSectionWriting")]
pub(in crate::insights) enum Status {
    Idle,
    Writing {
        attempt: String,
        started_at: String,
    },
    Complete {
        attempt: String,
        at: String,
    },
    Failed {
        attempt: String,
        reason: String,
        at: String,
    },
}

struct Entry {
    key: String,
    owner: String,
    status: Status,
}

#[derive(Default)]
struct Entries {
    attempts: HashMap<String, Entry>,
    latest: HashMap<String, String>,
}

#[derive(Default)]
pub(in crate::insights) struct Runs(Mutex<Entries>);

impl Runs {
    pub(super) fn status(&self, key: &str) -> Status {
        let entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        entries
            .latest
            .get(key)
            .and_then(|attempt| entries.attempts.get(attempt))
            .map_or(Status::Idle, |entry| entry.status.clone())
    }

    fn existing(entries: &Entries, key: &str, attempt: &str) -> Result<Option<Status>, AppError> {
        if let Some(entry) = entries.attempts.get(attempt) {
            if entry.key != key {
                return Err(AppError::usage(
                    "This attempt belongs to a different report scope or section.",
                ));
            }
            return Ok(Some(entry.status.clone()));
        }
        Ok(None)
    }

    pub(super) fn reserve(&self, key: String, attempt: String) -> Result<(Status, bool), AppError> {
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(status) = Self::existing(&entries, &key, &attempt)? {
            return Ok((status, false));
        }
        // Keep receipts for this dashboard's lifetime; never silently evict one
        // and interpret a repeated request as permission to spend again.
        if entries.attempts.len() >= 1000 {
            return Err(AppError::configuration(
                "The dashboard's report attempt limit is reached.",
            ));
        }
        if let Some((owner, status)) = entries
            .latest
            .get(&key)
            .and_then(|id| entries.attempts.get(id))
            .filter(|entry| matches!(entry.status, Status::Writing { .. }))
            .map(|entry| (entry.owner.clone(), entry.status.clone()))
        {
            entries.attempts.insert(
                attempt,
                Entry {
                    key,
                    owner,
                    status: status.clone(),
                },
            );
            return Ok((status, false));
        }
        let status = Status::Writing {
            attempt: attempt.clone(),
            started_at: now(),
        };
        entries.latest.insert(key.clone(), attempt.clone());
        entries.attempts.insert(
            attempt.clone(),
            Entry {
                key,
                owner: attempt,
                status: status.clone(),
            },
        );
        Ok((status, true))
    }

    fn finish(&self, attempt: &str, failure: Option<String>) {
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let status = match failure {
            Some(reason) => Status::Failed {
                attempt: attempt.into(),
                reason: reason.chars().take(2048).collect(),
                at: now(),
            },
            None => Status::Complete {
                attempt: attempt.into(),
                at: now(),
            },
        };
        for entry in entries
            .attempts
            .values_mut()
            .filter(|entry| entry.owner == attempt)
        {
            entry.status = status.clone();
        }
    }
}

pub(super) fn key(prepared: &PreparedDocument, kind: ReportSectionKind) -> String {
    format!("{}:{kind:?}", prepared.scope_key)
}

pub(super) async fn start(
    state: Arc<Dash>,
    prepared: PreparedDocument,
    kind: ReportSectionKind,
    attempt: String,
) -> Result<Status, AppError> {
    if attempt.len() != 32 || !attempt.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(AppError::usage(
            "A report attempt needs a unique 32-character hexadecimal ID.",
        ));
    }
    let key = key(&prepared, kind);
    {
        let entries = state
            .reflections
            .reports
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(status) = Runs::existing(&entries, &key, &attempt)? {
            return Ok(status);
        }
    }
    crate::insights::assistant(&state).await?;
    let permit = state.questions.clone().try_acquire_owned().map_err(|_| {
        AppError::configuration("Mashy is busy. Wait for the current writing to finish.")
    })?;
    let (status, started) = state.reflections.reports.reserve(key, attempt.clone())?;
    if !started {
        return Ok(status);
    }
    let mut guard = Unfinished(Some((state.clone(), attempt)));
    tokio::spawn(async move {
        let _permit = permit;
        let result = async {
            let page = super::read_prepared(&state, prepared).await?;
            crate::insights::reflection::section::write(&state, &page, kind).await
        }
        .await;
        guard.finish(result.err().map(|error| error.error.message));
    });
    Ok(status)
}

pub(super) struct Unfinished(pub(super) Option<(Arc<Dash>, String)>);
impl Unfinished {
    pub(super) fn finish(&mut self, failure: Option<String>) {
        if let Some((state, attempt)) = self.0.take() {
            state.reflections.reports.finish(&attempt, failure);
        }
    }
}
impl Drop for Unfinished {
    fn drop(&mut self) {
        self.finish(Some(
            "Writing stopped unexpectedly. Read the report before explicitly trying again.".into(),
        ));
    }
}
fn now() -> String {
    jiff::Timestamp::now().to_string()
}

#[cfg(test)]
mod tests {
    use super::{Runs, Status};

    #[tokio::test]
    async fn background_attempt_survives_start_return_and_polling_never_retries_failures() {
        use crate::insights::reflection::section::tests::{Mode, fixture, page};
        use mash_app::core::insights::documents::ReportSectionKind;
        for (mode, succeeds, expected_calls) in [(Mode::Writes, true, 1), (Mode::Rejects, false, 2)]
        {
            let fixture = fixture(mode).await;
            let prepared = page().prepared;
            let key = super::key(&prepared, ReportSectionKind::Summary);
            let attempt = "a".repeat(32);
            let started = super::start(
                fixture.dash.clone(),
                prepared.clone(),
                ReportSectionKind::Summary,
                attempt.clone(),
            )
            .await
            .unwrap();
            assert!(matches!(started, Status::Writing { .. }));
            let finished = tokio::time::timeout(std::time::Duration::from_secs(5), async {
                loop {
                    let status = fixture.dash.reflections.reports.status(&key);
                    if !matches!(status, Status::Writing { .. }) {
                        break status;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(matches!(finished, Status::Complete { .. }), succeeds);
            let repeated = super::start(
                fixture.dash.clone(),
                prepared,
                ReportSectionKind::Summary,
                attempt,
            )
            .await
            .unwrap();
            assert_eq!(repeated, finished);
            for _ in 0..3 {
                assert_eq!(fixture.dash.reflections.reports.status(&key), finished);
            }
            assert_eq!(
                fixture
                    .server
                    .requests
                    .lock()
                    .unwrap()
                    .iter()
                    .filter(|(path, _)| path == "/chat/completions")
                    .count(),
                expected_calls
            );
        }
    }

    #[test]
    fn repeated_attempts_never_restart_and_new_attempt_retries_only_its_section() {
        let runs = Runs::default();
        let (first, started) = runs.reserve("summary".into(), "a".into()).unwrap();
        assert!(started);
        assert_eq!(
            runs.reserve("summary".into(), "a".into()).unwrap(),
            (first.clone(), false)
        );
        assert_eq!(
            runs.reserve("summary".into(), "b".into()).unwrap(),
            (first, false)
        );
        assert!(runs.reserve("topics".into(), "a".into()).is_err());
        runs.reserve("topics".into(), "c".into()).unwrap();
        runs.finish("c", None);
        let topics = runs.status("topics");
        runs.finish("a", Some("failed".into()));
        assert!(matches!(runs.status("summary"), Status::Failed { .. }));
        assert!(!runs.reserve("summary".into(), "a".into()).unwrap().1);
        assert!(!runs.reserve("summary".into(), "b".into()).unwrap().1);
        assert!(runs.reserve("summary".into(), "d".into()).unwrap().1);
        assert_eq!(runs.status("topics"), topics);
        runs.finish("d", None);
        assert!(!runs.reserve("summary".into(), "d".into()).unwrap().1);
        assert!(!runs.reserve("summary".into(), "b".into()).unwrap().1);
        assert!(!runs.reserve("summary".into(), "a".into()).unwrap().1);
    }
}

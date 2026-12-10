//! One writing per month at a time. The page asks Mashy to write a month as
//! soon as it opens one with nothing written, so two tabs, or a page drawn
//! twice, can ask together: the first request starts the writing and later
//! ones are told it is under way. At most [`MAX_WRITINGS`] run at once. The
//! writing runs apart from the request that started it, and how it ended is
//! kept in memory: a failure stays, shown with the month, until the reader
//! asks again. Nothing is retried by itself.
use super::Period;
use crate::{AppError, Dash};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Months that may be written at once.
const MAX_WRITINGS: usize = 2;

/// A month's writing, as the page is told about it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
#[schemars(rename = "ReflectionWriting")]
pub(crate) enum Writing {
    /// Mashy is writing the month.
    Writing { started_at: String },
    /// The last writing ended without a saved reflection.
    Failed { reason: String, at: String },
}

/// The dashboard reads only its own machine's history, so a month is named
/// by its instants and zone, however its bounds are written.
pub(super) type Key = (jiff::Timestamp, jiff::Timestamp, String);

/// The writings this dashboard has started, by month.
#[derive(Default)]
pub(crate) struct Writings(Mutex<HashMap<Key, Writing>>);

impl Writings {
    fn runs(&self) -> MutexGuard<'_, HashMap<Key, Writing>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How the month's writing stands, if one was started.
    pub(super) fn of(&self, period: &Period) -> Option<Writing> {
        let key = key(period).ok()?;
        self.runs().get(&key).cloned()
    }

    fn end(&self, key: &Key, failure: Option<String>) {
        let mut runs = self.runs();
        match failure {
            Some(reason) => runs.insert(key.clone(), Writing::Failed { reason, at: now() }),
            None => runs.remove(key),
        };
    }
}

/// The period checked: two RFC 3339 instants, the first before the second,
/// and a time zone named the IANA way.
pub(super) fn key(period: &Period) -> Result<Key, AppError> {
    let instant = |text: &str| {
        (text.len() <= 40)
            .then(|| text.parse::<jiff::Timestamp>().ok())
            .flatten()
    };
    let zone = &period.tz;
    let named = !zone.is_empty()
        && zone.len() <= 64
        && zone
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '_' | '-' | '+'))
        && !zone.starts_with(['/', '-', '+'])
        && !zone.split('/').any(str::is_empty);
    match (instant(&period.start), instant(&period.end)) {
        (Some(start), Some(end)) if named && start < end => Ok((start, end, zone.clone())),
        _ => Err(AppError::usage(
            "a reflection's period needs RFC 3339 start and end and an IANA time zone",
        )),
    }
}

/// Start writing the month, or report the writing already under way.
pub(super) async fn start(state: Arc<Dash>, period: Period) -> Result<Writing, AppError> {
    let key = key(&period)?;
    // Refuse at once what could never start: Mashy off, or no key.
    crate::insights::interpret::assistant(&state).await?;
    let started = {
        let mut runs = state.reflections.runs();
        if let Some(writing @ Writing::Writing { .. }) = runs.get(&key) {
            return Ok(writing.clone());
        }
        let under_way = runs
            .values()
            .filter(|run| matches!(run, Writing::Writing { .. }))
            .count();
        if under_way >= MAX_WRITINGS {
            return Err(AppError::configuration(
                "Mashy is writing other months. Try again when one is done.",
            ));
        }
        let writing = Writing::Writing { started_at: now() };
        runs.insert(key.clone(), writing.clone());
        writing
    };
    let mut guard = Unfinished(Some((state.clone(), key)));
    tokio::spawn(async move {
        let failure = super::generate(&state, period)
            .await
            .err()
            .map(|error| error.error.message);
        guard.finish(failure);
    });
    Ok(started)
}

/// Marks a writing failed if its task ends without saying how it ended.
struct Unfinished(Option<(Arc<Dash>, Key)>);

impl Unfinished {
    fn finish(&mut self, failure: Option<String>) {
        if let Some((state, key)) = self.0.take() {
            state.reflections.end(&key, failure);
        }
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        self.finish(Some(
            "The writing stopped unexpectedly. Nothing was saved.".to_owned(),
        ));
    }
}

/// Now, in RFC 3339 to the second.
pub(super) fn now() -> String {
    jiff::Timestamp::now()
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

//! One writing per month at a time. The page asks Mashy to write a month as
//! soon as it opens one with nothing written, so two tabs, or a page drawn
//! twice, can ask together: the first request starts the writing and later
//! ones are told it is under way. At most [`MAX_WRITINGS`] run at once. The
//! writing runs apart from the request that started it, and how it ended is
//! kept in memory: a failure stays, shown with the month, until the reader
//! asks again. Nothing is retried by itself beyond the one fresh
//! conversation an automatic writing may get (see [`super::Asked`]).
use super::{Asked, Period};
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
/// by its instants and its zone's offsets over it, however its bounds are
/// written and whichever name the zone goes by: `Asia/Saigon` and
/// `Asia/Ho_Chi_Minh` are one month. The Insights runtime names a saved
/// writeup by the same rule (`Period.identity` in `reflection/models.py`).
pub(super) type Key = (jiff::Timestamp, jiff::Timestamp, String);

/// The longest period a reflection reads, as the Insights runtime allows.
const MAX_PERIOD_DAYS: i64 = 366;

/// The writings this dashboard has started, by month.
#[derive(Default)]
pub(crate) struct Writings {
    months: Mutex<HashMap<Key, Writing>>,
    pub(in crate::insights) reports: crate::insights::documents::writing::Runs,
    /// Two sections may start together; serialize scoring so the second reuses paid results.
    pub(in crate::insights) scoring: tokio::sync::Mutex<()>,
}

impl Writings {
    fn runs(&self) -> MutexGuard<'_, HashMap<Key, Writing>> {
        self.months.lock().unwrap_or_else(PoisonError::into_inner)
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

/// The period checked: two RFC 3339 instants, the first before the second
/// and at most a year apart, and a time zone named the IANA way.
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
    let longest = jiff::SignedDuration::from_hours(24 * MAX_PERIOD_DAYS);
    match (instant(&period.start), instant(&period.end)) {
        (Some(start), Some(end))
            if named && start < end && start.duration_until(end) <= longest =>
        {
            Ok((start, end, offsets(zone, start, end)))
        }
        _ => Err(AppError::usage(
            "a reflection's period needs RFC 3339 start and end at most a year apart and an IANA time zone",
        )),
    }
}

/// The zone's UTC offset at each whole hour from `start` until `end`, as runs
/// of `seconds@hour` where it changes; at most 8,784 hours are read. A zone
/// this build does not know keeps its name, and the Insights runtime decides.
fn offsets(zone: &str, start: jiff::Timestamp, end: jiff::Timestamp) -> String {
    let Ok(time_zone) = jiff::tz::TimeZone::get(zone) else {
        return format!("zone:{zone}");
    };
    let mut runs = Vec::new();
    let mut previous = None;
    let mut at = start;
    let mut hour = 0_u32;
    while at < end {
        let seconds = time_zone.to_offset(at).seconds();
        if previous != Some(seconds) {
            runs.push(format!("{seconds}@{hour}"));
            previous = Some(seconds);
        }
        let Ok(next) = at.checked_add(jiff::SignedDuration::from_hours(1)) else {
            break;
        };
        at = next;
        hour += 1;
    }
    runs.join(";")
}

/// Start writing the month, or report the writing already under way.
pub(super) async fn start(
    state: Arc<Dash>,
    period: Period,
    asked: Asked,
) -> Result<Writing, AppError> {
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
        let failure = super::generate(&state, period, asked)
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

#[cfg(test)]
mod tests {
    use super::{Period, key};

    fn month(start: &str, end: &str, tz: &str) -> Period {
        Period {
            start: start.into(),
            end: end.into(),
            tz: tz.into(),
        }
    }

    const NOVEMBER: (&str, &str) = ("2026-11-01T00:00:00+07:00", "2026-11-30T17:00:00.000Z");

    #[test]
    fn zone_names_with_the_same_offsets_are_one_month() {
        let (start, end) = NOVEMBER;
        let saigon = key(&month(start, end, "Asia/Saigon")).unwrap();
        assert_eq!(saigon, key(&month(start, end, "Asia/Ho_Chi_Minh")).unwrap());
        assert_eq!(saigon.2, "25200@0");
        let (start, end) = ("2026-11-01T00:00:00+01:00", "2026-12-01T00:00:00+01:00");
        assert_eq!(
            key(&month(start, end, "Europe/Berlin")).unwrap(),
            key(&month(start, end, "Europe/Paris")).unwrap()
        );
    }

    #[test]
    fn a_clock_change_in_one_zone_only_is_another_month() {
        let (start, end) = ("2026-03-01T00:00:00+01:00", "2026-04-01T00:00:00+02:00");
        let berlin = key(&month(start, end, "Europe/Berlin")).unwrap();
        // The same runs the Insights runtime writes for this month.
        assert_eq!(berlin.2, "3600@0;7200@674");
        assert_ne!(berlin, key(&month(start, end, "Africa/Lagos")).unwrap());
    }

    #[test]
    fn a_period_longer_than_a_year_is_refused() {
        let year = month("2026-01-01T00:00:00Z", "2027-01-02T00:00:00Z", "UTC");
        assert!(key(&year).is_ok());
        let longer = month("2026-01-01T00:00:00Z", "2027-01-03T00:00:00Z", "UTC");
        assert!(key(&longer).is_err());
    }
}

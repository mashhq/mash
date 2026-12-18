//! Count copied prompts once and keep local calendar boundaries distinct.
use super::{Lineage, PeriodHistory, Result, Work};
use crate::insights::reflection::Error;
use jiff::{SignedDuration, civil::Weekday as CivilWeekday};
use mash_protocol::insights::reflection::{LateSessions, Numbers, Weekday};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn measure(
    history: &PeriodHistory<'_>,
    lineage: &Lineage<'_>,
    work: &Work<'_>,
) -> Result<Numbers> {
    let mut weekdays = [0_u64; 7];
    let mut hours = [0_u64; 24];
    let mut dates = BTreeSet::new();
    let mut prompts = 0;
    let mut copies = 0;
    for prompt in &history.prompts {
        work.check()?;
        if lineage.is_copy(prompt.message.row) {
            copies += 1;
            continue;
        }
        prompts += 1;
        let weekday = match prompt.local.date().weekday() {
            CivilWeekday::Monday => 0,
            CivilWeekday::Tuesday => 1,
            CivilWeekday::Wednesday => 2,
            CivilWeekday::Thursday => 3,
            CivilWeekday::Friday => 4,
            CivilWeekday::Saturday => 5,
            CivilWeekday::Sunday => 6,
        };
        weekdays[weekday] += 1;
        let hour = usize::try_from(prompt.local.hour()).map_err(|_| Error::CalendarRange)?;
        hours[hour] += 1;
        dates.insert(prompt.local.date());
    }
    let (start, end) = history.period.bounds_ms;
    let first = history.period.local(start)?.date();
    // The released calculation subtracts one microsecond in LOCAL civil
    // time after projecting the truncated millisecond end, not one ms and
    // not one instant microsecond before a skipped local calendar date.
    let last = history
        .period
        .local(end)?
        .checked_sub(SignedDuration::from_nanos(1000))
        .map_err(|_| Error::CalendarRange)?
        .date();
    let days = last
        .since(first)
        .map_err(|_| Error::CalendarRange)?
        .get_days()
        + 1;
    Ok(Numbers {
        busiest_weekday: busiest(&weekdays).map(|day| match day {
            0 => Weekday::Monday,
            1 => Weekday::Tuesday,
            2 => Weekday::Wednesday,
            3 => Weekday::Thursday,
            4 => Weekday::Friday,
            5 => Weekday::Saturday,
            _ => Weekday::Sunday,
        }),
        peak_hour: busiest(&hours)
            .map(u8::try_from)
            .transpose()
            .map_err(|_| Error::CalendarRange)?,
        days_active: u64::try_from(dates.len()).map_err(|_| Error::CalendarRange)?,
        days_in_period: u64::try_from(days).map_err(|_| Error::CalendarRange)?,
        prompts,
        automated_messages_excluded: history.dataset.excluded_automated_messages,
        copied_prompts_excluded: copies,
    })
}

fn busiest(counts: &[u64]) -> Option<usize> {
    let maximum = counts.iter().copied().max()?;
    (maximum != 0)
        .then(|| counts.iter().position(|count| *count == maximum))
        .flatten()
}

pub(super) fn late_sessions(
    history: &PeriodHistory<'_>,
    core: &super::Core<'_>,
    work: &Work<'_>,
) -> Result<LateSessions> {
    let mut nights = BTreeSet::new();
    let mut repositories = BTreeMap::new();
    for prompt in &history.prompts {
        work.check()?;
        if core.lineage.is_copy(prompt.message.row) || prompt.local.hour() >= 5 {
            continue;
        }
        let row = prompt.message.row;
        let key = (row.source_id.as_str(), row.chat_id.as_str());
        if nights.insert((key, prompt.local.date()))
            && let Some(Some(repository)) = core.repositories.get(&key)
        {
            *repositories.entry(repository).or_insert(0_u64) += 1;
        }
    }
    let top = repositories
        .iter()
        .min_by(|(left, a), (right, b)| b.cmp(a).then_with(|| left.cmp(right)))
        .map(|(repository, _)| (*repository).clone());
    Ok(LateSessions {
        after_hour: 0,
        before_hour: 5,
        sessions: u64::try_from(nights.len()).map_err(|_| Error::CalendarRange)?,
        top_repository: top,
    })
}

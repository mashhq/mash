//! Python's full civil year range, including the final day Jiff Timestamp omits.
use super::{Error, Result, Work};
use jiff::{
    Timestamp,
    civil::{Date, DateTime},
    tz::{AmbiguousOffset, Offset, TimeZone},
};
use std::collections::BTreeSet;

pub(super) fn local_day(milliseconds: i64, zone: &TimeZone, work: &Work<'_>) -> Result<Date> {
    work.check()?;
    // datetime.fromtimestamp first constructs the UTC civil date. An offset
    // cannot rescue UTC year0/10000 into Python's supported local year range.
    if !(-62_135_596_800_000..253_402_300_800_000).contains(&milliseconds) {
        return Err(Error::Invalid("unusable timeline UTC date"));
    }
    let date = if let Ok(timestamp) = Timestamp::from_millisecond(milliseconds) {
        timestamp.to_zoned_datetime(zone.clone()).date()
    } else {
        let utc = Date::constant(1970, 1, 1)
            .checked_add(jiff::Span::new().days(milliseconds.div_euclid(86_400_000)))
            .and_then(|date| {
                date.at(0, 0, 0, 0).checked_add(
                    jiff::Span::new().milliseconds(milliseconds.rem_euclid(86_400_000)),
                )
            })
            .map_err(|_| Error::Invalid("unusable timeline UTC date"))?;
        edge_local(utc, zone, work)?.date()
    };
    if !(1..=9999).contains(&date.year()) {
        return Err(Error::Invalid("unusable timeline local date"));
    }
    Ok(date)
}

fn candidates(offset: AmbiguousOffset) -> [Option<Offset>; 2] {
    match offset {
        AmbiguousOffset::Unambiguous { offset } => [Some(offset), None],
        AmbiguousOffset::Gap { before, after } | AmbiguousOffset::Fold { before, after } => {
            [Some(before), Some(after)]
        }
    }
}

/// Resolve the actual timezone's civil offsets, not a guessed nearby year's
/// offset. A candidate is valid only when local=UTC+offset and the timezone
/// permits that exact offset at that local time. Gaps never validate.
fn edge_local(utc: DateTime, zone: &TimeZone, work: &Work<'_>) -> Result<DateTime> {
    let mut pending: Vec<_> = candidates(zone.to_ambiguous_timestamp(utc).offset())
        .into_iter()
        .flatten()
        .collect();
    let mut seen = BTreeSet::new();
    while let Some(offset) = pending.pop() {
        work.check()?;
        if !seen.insert(offset.seconds()) {
            continue;
        }
        work.allocation(seen.len().saturating_mul(128))?;
        let Ok(local) = utc.checked_add(jiff::Span::new().seconds(i64::from(offset.seconds())))
        else {
            continue;
        };
        let actual = zone.to_ambiguous_timestamp(local).offset();
        let valid = match actual {
            AmbiguousOffset::Unambiguous { offset: actual } => offset == actual,
            AmbiguousOffset::Fold { before, after } => offset == before || offset == after,
            AmbiguousOffset::Gap { .. } => false,
        };
        if valid {
            return Ok(local);
        }
        pending.extend(
            candidates(actual)
                .into_iter()
                .flatten()
                .filter(|offset| !seen.contains(&offset.seconds())),
        );
    }
    Err(Error::Invalid("unusable timeline local date"))
}

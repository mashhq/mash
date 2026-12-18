//! Released reflection keys use exact UTC microseconds and hourly offset runs.
use super::{Error, Result, Work};
use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use mash_protocol::insights::reflection::Period;
use sha2::{Digest, Sha256};
use std::fmt::Write as _;

pub(in crate::insights) struct Resolved {
    pub original: Period,
    #[cfg(test)]
    pub start_us: i64,
    #[cfg(test)]
    pub end_us: i64,
    pub bounds_ms: (i64, i64),
    pub zone: TimeZone,
    pub identity: [String; 3],
}

/// No OS files/aliases: reflection uses the product's bundled IANA vocabulary.
pub(in crate::insights) fn resolve(period: &Period, work: &Work<'_>) -> Result<Resolved> {
    work.check()?;
    work.allocation(
        period
            .start
            .capacity()
            .saturating_add(period.end.capacity())
            .saturating_add(period.time_zone.capacity())
            .saturating_mul(2)
            .saturating_add(512 * 1024),
    )?;
    let parse = |value: &str| {
        crate::insights::dates::parse(value)
            .map(|value| value.instant())
            .ok_or(Error::InvalidPeriod("period requires aware ISO datetimes"))
    };
    let start_us = parse(&period.start)?;
    let end_us = parse(&period.end)?;
    if end_us <= start_us || end_us - start_us > 366 * 86_400_000_000 {
        return Err(Error::InvalidPeriod(
            "period must span more than zero and at most366 days",
        ));
    }
    if !mash_model::platform::time_zone::is_time_zone(&period.time_zone) {
        return Err(Error::InvalidPeriod("choose a known IANA time zone"));
    }
    let zone = jiff::tz::db()
        .get(&period.time_zone)
        .map_err(|_| Error::InvalidPeriod("choose a known IANA time zone"))?;
    let mut runs = String::new();
    let mut previous = None;
    let hours = (end_us - start_us + 3_600_000_000 - 1) / 3_600_000_000;
    for hour in 0..hours {
        work.check()?;
        let micros = start_us + hour * 3_600_000_000;
        let offset = offset(&zone, micros)?;
        if previous != Some(offset) {
            if previous.is_some() {
                runs.push(';');
            }
            write!(runs, "{offset}@{hour}").map_err(|_| Error::CalendarRange)?;
            previous = Some(offset);
        }
    }
    Ok(Resolved {
        original: period.clone(),
        #[cfg(test)]
        start_us,
        #[cfg(test)]
        end_us,
        bounds_ms: (milliseconds(start_us), milliseconds(end_us)),
        zone,
        identity: [utc(start_us)?, utc(end_us)?, runs],
    })
}

/// Exact civil conversion also covers the final UTC day excluded by Timestamp.
fn utc(micros: i64) -> Result<String> {
    let days = micros.div_euclid(86_400_000_000);
    let clock = micros.rem_euclid(86_400_000_000);
    let date = jiff::civil::Date::new(1970, 1, 1)
        .map_err(|_| Error::CalendarRange)?
        .checked_add(jiff::Span::new().days(days))
        .map_err(|_| Error::CalendarRange)?;
    if !(1..=9999).contains(&date.year()) {
        return Err(Error::CalendarRange);
    }
    let seconds = clock / 1_000_000;
    let mut value = format!(
        "{date}T{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    let fraction = clock % 1_000_000;
    if fraction != 0 {
        write!(value, ".{fraction:06}").map_err(|_| Error::CalendarRange)?;
    }
    value.push_str("+00:00");
    Ok(value)
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "preserve Python datetime.timestamp()*1000 then int truncation"
)]
fn milliseconds(micros: i64) -> i64 {
    (((micros / 1_000_000) as f64 + (micros % 1_000_000) as f64 / 1_000_000.0) * 1000.0) as i64
}

fn offset(zone: &TimeZone, micros: i64) -> Result<i32> {
    if let Ok(offset) = zone.to_fixed_offset() {
        return Ok(offset.seconds());
    }
    let instant = Timestamp::from_microsecond(micros).map_err(|_| Error::CalendarRange)?;
    Ok(zone.to_offset(instant).seconds())
}

impl Resolved {
    #[expect(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        reason = "Python datetime.fromtimestamp receives created_at/1000 as float seconds and rounds fractional microseconds ties-to-even"
    )]
    fn timestamp_micros(milliseconds: i64) -> Result<i64> {
        let seconds = milliseconds as f64 / 1000.0;
        let whole = seconds.floor();
        let fraction = ((seconds - whole) * 1_000_000.0).round_ties_even() as i64;
        let micros = (whole as i64)
            .checked_mul(1_000_000)
            .and_then(|value| value.checked_add(fraction))
            .ok_or(Error::CalendarRange)?;
        Ok(micros)
    }

    pub fn local(&self, milliseconds: i64) -> Result<DateTime> {
        self.local_from_us(Self::timestamp_micros(milliseconds)?)
    }

    /// A chat start uses local ISO seconds, including historical offset seconds.
    pub fn seconds_iso(&self, milliseconds: i64) -> Result<String> {
        let micros = Self::timestamp_micros(milliseconds)?;
        let local = self.local_from_us(micros)?;
        let seconds = offset(&self.zone, micros)?;
        let magnitude = seconds.unsigned_abs();
        let mut output = format!(
            "{}T{:02}:{:02}:{:02}{}{:02}:{:02}",
            local.date(),
            local.hour(),
            local.minute(),
            local.second(),
            if seconds < 0 { '-' } else { '+' },
            magnitude / 3600,
            magnitude / 60 % 60
        );
        if magnitude % 60 != 0 {
            write!(output, ":{:02}", magnitude % 60).map_err(|_| Error::CalendarRange)?;
        }
        Ok(output)
    }

    pub fn local_from_us(&self, micros: i64) -> Result<DateTime> {
        let seconds = offset(&self.zone, micros)?;
        let local = micros
            .checked_add(i64::from(seconds) * 1_000_000)
            .ok_or(Error::CalendarRange)?;
        let text = utc(local)?;
        text[..text.len() - 6]
            .parse()
            .map_err(|_| Error::CalendarRange)
    }

    /// Byte-compatible paid-work key; the authenticated group supplies its directory.
    pub fn key(&self, nodes: Option<&[String]>, work: &Work<'_>) -> Result<String> {
        work.check()?;
        let mut bytes = self
            .original
            .start
            .capacity()
            .saturating_add(self.original.end.capacity())
            .saturating_add(self.original.time_zone.capacity())
            .saturating_add(512 * 1024);
        let mut sorted = std::collections::BTreeMap::new();
        if let Some(nodes) = nodes {
            bytes = bytes.saturating_add(nodes.len().saturating_mul(256));
            for node in nodes {
                bytes = bytes.saturating_add(node.capacity().saturating_mul(8));
            }
            work.allocation(bytes)?;
            for node in nodes {
                work.check()?;
                *sorted.entry(node.as_str()).or_insert(0_usize) += 1;
            }
        }
        work.allocation(bytes)?;
        let mut ordered = Vec::new();
        for (node, count) in sorted {
            work.check()?;
            ordered.extend(std::iter::repeat_n(node, count));
        }
        let nodes = nodes.map(|_| ordered);
        let mut digest = Sha256::new();
        super::hash_json(&mut digest, &(nodes, &self.identity), work)?;
        Ok(super::hex(&digest.finalize()))
    }
}

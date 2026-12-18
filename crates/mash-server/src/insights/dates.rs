//! Python 3.12 fromisoformat's aware inputs and Pydantic's JSON normalization.
use jiff::civil::{Date, DateTime, ISOWeekDate, Weekday};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::fmt::Write;

#[cfg(test)]
#[path = "dates_tests.rs"]
mod tests;

pub(super) struct Aware {
    encoded: String,
    instant: i64,
}

impl Aware {
    pub(super) fn instant(&self) -> i64 {
        self.instant
    }
}

impl<'de> Deserialize<'de> for Aware {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let value = String::deserialize(decoder)?;
        parse(&value)
            .ok_or_else(|| D::Error::custom("analysis date requires an aware ISO datetime"))
    }
}

impl Serialize for Aware {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.encoded)
    }
}

fn digits(value: &str) -> Option<i16> {
    value
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then_some(())?;
    value.parse().ok()
}

// Match CPython 3.12's separator choice, including ambiguous basic week dates.
// Date characters are ASCII; the single separator after them may be Unicode.
fn boundary(value: &str) -> Option<usize> {
    let bytes = value.as_bytes();
    if bytes.len() < 7 {
        return None;
    }
    if bytes.get(4) == Some(&b'-') {
        if bytes.get(5) == Some(&b'W') {
            if bytes.get(8) == Some(&b'-') {
                if bytes.len() == 9 {
                    return None;
                }
                if bytes.get(10).is_some_and(u8::is_ascii_digit) {
                    return Some(8);
                }
                return Some(10);
            }
            return Some(8);
        }
        return Some(10);
    }
    if bytes.get(4) == Some(&b'W') {
        let mut index = 7;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        return Some(if index < 9 {
            index
        } else if index.is_multiple_of(2) {
            7
        } else {
            8
        });
    }
    Some(8)
}

fn date(value: &str) -> Option<Date> {
    if !value.is_ascii() || !matches!(value.len(), 7 | 8 | 10) {
        return None;
    }
    let year = digits(value.get(..4)?)?;
    if !(1..=9999).contains(&year) {
        return None;
    }
    let dashed = value.as_bytes().get(4) == Some(&b'-');
    let start = if dashed { 5 } else { 4 };
    let result = if value.as_bytes().get(start) == Some(&b'W') {
        let week = i8::try_from(digits(value.get(start + 1..start + 3)?)?).ok()?;
        let tail = value.get(start + 3..)?;
        let day = match (dashed, tail) {
            (_, "") => 1,
            (true, tail) if tail.len() == 2 && tail.starts_with('-') => digits(&tail[1..])?,
            (false, tail) if tail.len() == 1 => digits(tail)?,
            _ => return None,
        };
        let weekday = Weekday::from_monday_one_offset(i8::try_from(day).ok()?).ok()?;
        ISOWeekDate::new(year, week, weekday).ok()?.date()
    } else {
        if dashed && value.as_bytes().get(7) != Some(&b'-') {
            return None;
        }
        let month = i8::try_from(digits(value.get(start..start + 2)?)?).ok()?;
        let day_start = start + 2 + usize::from(dashed);
        let day = i8::try_from(digits(value.get(day_start..)?)?).ok()?;
        Date::new(year, month, day).ok()?
    };
    (1..=9999).contains(&result.year()).then_some(result)
}

fn clock(value: &str) -> Option<([i8; 3], i32)> {
    if !value.is_ascii() {
        return None;
    }
    let split = value.find(['.', ',']).unwrap_or(value.len());
    let body = &value[..split];
    let mut parts = [0; 3];
    if body.contains(':') {
        for (index, part) in body.split(':').enumerate() {
            if index >= 3 || part.len() != 2 {
                return None;
            }
            parts[index] = i8::try_from(digits(part)?).ok()?;
        }
    } else {
        if !matches!(body.len(), 2 | 4 | 6) {
            return None;
        }
        for (index, chunk) in body.as_bytes().as_chunks::<2>().0.iter().enumerate() {
            parts[index] = i8::try_from(digits(std::str::from_utf8(chunk).ok()?)?).ok()?;
        }
    }
    let microseconds = if split < value.len() {
        let fraction = &value[split + 1..];
        if fraction.is_empty() || !fraction.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let count = fraction.len().min(6);
        fraction[..count].parse::<i32>().ok()? * 10_i32.pow(u32::try_from(6 - count).ok()?)
    } else {
        0
    };
    Some((parts, microseconds))
}

fn offset(value: &str) -> Option<i64> {
    if value == "Z" {
        return Some(0);
    }
    let sign = match value.as_bytes().first() {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => return None,
    };
    let ([hours, minutes, seconds], fraction) = clock(value.get(1..)?)?;
    let seconds = i64::from(hours) * 3600 + i64::from(minutes) * 60 + i64::from(seconds);
    // CPython's C parser treats an all-zero H:M:S offset as UTC, even when
    // it has a fractional suffix. Nonzero offsets retain microseconds.
    let micros = if seconds == 0 {
        0
    } else {
        seconds * 1_000_000 + i64::from(fraction)
    };
    (micros < 86_400_000_000).then_some(sign * micros)
}

pub(super) fn parse(value: &str) -> Option<Aware> {
    let boundary = boundary(value)?;
    let day = date(value.get(..boundary)?)?;
    let suffix = value.get(boundary..)?;
    let separator = suffix.chars().next()?;
    let time = suffix.get(separator.len_utf8()..)?;
    let zone = time.find(['+', '-', 'Z'])?;
    let (time, zone) = time.split_at(zone);
    let ([hour, minute, second], microseconds) = clock(time)?;
    let civil = DateTime::new(
        day.year(),
        day.month(),
        day.day(),
        hour,
        minute,
        second,
        microseconds * 1000,
    )
    .ok()?;
    let offset = offset(zone)?;
    // Timestamp reserves offset headroom and cannot represent Python's final
    // UTC civil day in year9999. Exact civil days cover the entire Python
    // domain, including offsets whose UTC instant crosses year0/year10000.
    let days = i64::from(day.since(Date::new(1970, 1, 1).ok()?).ok()?.get_days());
    let seconds = days.checked_mul(86_400)?
        + i64::from(civil.hour()) * 3600
        + i64::from(civil.minute()) * 60
        + i64::from(civil.second());
    let instant = seconds
        .checked_mul(1_000_000)?
        .checked_add(i64::from(microseconds))?
        .checked_sub(offset)?;
    let mut encoded = format!("{day}T{hour:02}:{minute:02}:{second:02}");
    if microseconds != 0 {
        write!(encoded, ".{microseconds:06}").ok()?;
    }
    if offset == 0 {
        encoded.push('Z');
    } else {
        // Pydantic 2.14's JSON serializer emits offset hours/minutes only,
        // while ordering above must retain the full original offset.
        let minutes = offset.abs() / 60_000_000;
        write!(
            encoded,
            "{}{:02}:{:02}",
            if offset < 0 { '-' } else { '+' },
            minutes / 60,
            minutes % 60
        )
        .ok()?;
    }
    Some(Aware { encoded, instant })
}

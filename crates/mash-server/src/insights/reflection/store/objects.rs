//! Saved schemas contain maps, scalar arrays and arrays of maps, never arrays
//! standing in for records. Serde structs otherwise accept positional arrays.
use super::{Error, Result, Work};
use crate::insights::chart_metadata::objects::Fields;
use serde_json::value::RawValue;

fn invalid() -> Error {
    Error::InvalidReflection("The saved reflection format is unsupported.")
}

pub(in crate::insights::reflection) fn records(
    raw: &RawValue,
    work: &Work<'_>,
    depth: usize,
) -> Result<()> {
    work.check()?;
    if depth > 16 {
        return Err(invalid());
    }
    let fields: Fields<'_> = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
    for (name, value) in fields.0 {
        work.check()?;
        if matches!(
            name.as_str(),
            "period"
                | "provenance"
                | "content"
                | "context"
                | "writeup"
                | "stale_writeup"
                | "coverage"
                | "read"
                | "numbers"
                | "late_sessions"
                | "memory"
                | "ref"
                | "record"
                | "example"
                | "was"
                | "now"
                | "generated_by"
                | "fix"
                | "based_on"
                | "automation"
                | "pushback"
                | "interruptions"
        ) && value.get().starts_with('[')
        {
            return Err(invalid());
        }
        if value.get().starts_with('{') {
            records(value, work, depth + 1)?;
        } else if value.get().starts_with('[') {
            let values: Vec<&RawValue> =
                serde_json::from_str(value.get()).map_err(|_| invalid())?;
            for value in values {
                work.check()?;
                if value.get().starts_with('[')
                    || (name == "evidence" && !value.get().starts_with('{'))
                {
                    return Err(invalid());
                }
                if value.get().starts_with('{') {
                    records(value, work, depth + 1)?;
                }
            }
        }
    }
    Ok(())
}

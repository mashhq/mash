//! Bounded Unicode excerpts and the original period-local second precision.
use super::{Resolved, Result, Work, label};
use crate::insights::reflection::Error;
use mash_protocol::insights::reflection::memory::{CitedMessage, CitedRecord, MemoryRow};

pub(super) fn prefix(value: &str, count: usize) -> &str {
    let end = value
        .char_indices()
        .nth(count)
        .map_or(value.len(), |(offset, _)| offset);
    &value[..end]
}

pub(super) fn local(at: i64, period: &Resolved) -> Result<String> {
    let date = period.local(at)?;
    let seconds = if let Ok(offset) = period.zone.to_fixed_offset() {
        offset.seconds()
    } else {
        let timestamp = jiff::Timestamp::from_millisecond(at).map_err(|_| Error::CalendarRange)?;
        period.zone.to_offset(timestamp).seconds()
    };
    let sign = if seconds < 0 { '-' } else { '+' };
    let seconds = seconds.unsigned_abs();
    let offset = if seconds % 60 == 0 {
        format!("{sign}{:02}:{:02}", seconds / 3600, seconds / 60 % 60)
    } else {
        format!(
            "{sign}{:02}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    };
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{offset}",
        date.year(),
        date.month(),
        date.day(),
        date.hour(),
        date.minute(),
        date.second()
    ))
}

pub(super) fn record(row: &MemoryRow, period: &Resolved, work: &Work<'_>) -> Result<CitedRecord> {
    work.check()?;
    let statement = prefix(&row.body, 280);
    Ok(CitedRecord {
        source_id: row.source_id.clone(),
        node: row.node.clone(),
        record_id: row.id.clone(),
        kind: row.kind.clone(),
        statement: statement.to_owned(),
        truncated: statement.len() < row.body.len(),
        project: label(row).map(str::to_owned),
        agent: row.agent.clone(),
        saved_at: local(row.first_saved_at, period)?,
        evidence: row.evidence.as_ref().map(|evidence| CitedMessage {
            source_id: row.source_id.clone(),
            chat_id: evidence.chat_id.clone(),
            message_id: evidence.message_id.clone(),
            quote: prefix(&evidence.quote, 400).to_owned(),
        }),
        icon: None,
    })
}

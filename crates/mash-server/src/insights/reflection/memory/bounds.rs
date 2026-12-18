//! Actual borrowed input capacities, bounded sorting/maps, and owned facts.
use super::{Error, Result, Work, cite, label, project_key};
use crate::insights::analysis::topics;
use mash_protocol::insights::reflection::memory::{
    ChangedMind, CitedRecord, EndedRecord, LeanedOn, MemoryFacts, MemoryLink, MemoryRead,
    MemoryRow, MemoryRows, SettledProject,
};

fn add(total: usize, value: usize) -> Result<usize> {
    total
        .checked_add(value)
        .ok_or_else(|| topics::Error::Budget.into())
}
fn multiply(value: usize, count: usize) -> Result<usize> {
    value
        .checked_mul(count)
        .ok_or_else(|| topics::Error::Budget.into())
}
fn invalid() -> Error {
    Error::InvalidDataset("invalid reflection memory rows")
}

fn text(value: &str, minimum: usize, maximum: usize, work: &Work<'_>) -> Result<()> {
    let mut count = 0;
    for (index, _) in value.chars().enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        count += 1;
        if count > maximum {
            return Err(invalid());
        }
    }
    if count < minimum {
        return Err(invalid());
    }
    Ok(())
}

fn row(row: &MemoryRow, work: &Work<'_>) -> Result<(usize, usize)> {
    if row.revision < 1 {
        return Err(invalid());
    }
    let mut bytes = 0;
    for value in [&row.source_id, &row.node, &row.id, &row.kind] {
        text(value, 1, 1024, work)?;
        bytes = add(bytes, value.capacity())?;
    }
    text(&row.body, 0, 65536, work)?;
    bytes = add(bytes, row.body.capacity())?;
    for value in [&row.state, &row.review, &row.agent].into_iter().flatten() {
        text(value, 1, 1024, work)?;
        bytes = add(bytes, value.capacity())?;
    }
    for value in [&row.project, &row.project_key, &row.project_name]
        .into_iter()
        .flatten()
    {
        text(value, 0, 65536, work)?;
        bytes = add(bytes, value.capacity())?;
    }
    let mut output = 1024;
    for value in [&row.source_id, &row.node, &row.id, &row.kind] {
        output = add(output, value.len())?;
    }
    output = add(output, cite::prefix(&row.body, 280).len())?;
    output = add(output, label(row).map_or(0, str::len))?;
    output = add(output, row.agent.as_ref().map_or(0, String::len))?;
    if let Some(evidence) = &row.evidence {
        for value in [&evidence.chat_id, &evidence.message_id] {
            text(value, 1, 1024, work)?;
            bytes = add(bytes, value.capacity())?;
            output = add(output, value.len())?;
        }
        text(&evidence.quote, 0, 65536, work)?;
        bytes = add(bytes, evidence.quote.capacity())?;
        output = add(output, row.source_id.len())?;
        output = add(output, cite::prefix(&evidence.quote, 400).len())?;
    }
    Ok((bytes, output))
}

fn measure(rows: &MemoryRows, work: &Work<'_>) -> Result<(usize, usize)> {
    work.check()?;
    if rows.records.len() > 2000
        || rows.links.len() > 2000
        || rows.reads.as_ref().is_some_and(|reads| reads.len() > 100)
    {
        return Err(invalid());
    }
    let mut bytes = add(
        size_of::<MemoryRows>(),
        multiply(rows.records.capacity(), size_of::<MemoryRow>())?,
    )?;
    bytes = add(
        bytes,
        multiply(rows.links.capacity(), size_of::<MemoryLink>())?,
    )?;
    let mut largest_output = 0;
    let mut largest_key = 0;
    for value in &rows.records {
        work.check()?;
        let (input, output) = row(value, work)?;
        bytes = add(bytes, input)?;
        largest_output = largest_output.max(output);
        largest_key = largest_key.max(project_key(value).map_or(0, str::len));
    }
    for link in &rows.links {
        work.check()?;
        for value in [&link.source_id, &link.record_id, &link.target_id] {
            text(value, 1, 1024, work)?;
            bytes = add(bytes, value.capacity())?;
        }
    }
    if let Some(reads) = &rows.reads {
        bytes = add(bytes, multiply(reads.capacity(), size_of::<MemoryRead>())?)?;
        for read in reads {
            work.check()?;
            if read.asked < 1 || read.agents.len() > 64 {
                return Err(invalid());
            }
            let (input, output) = row(&read.record, work)?;
            bytes = add(bytes, input)?;
            bytes = add(
                bytes,
                multiply(read.agents.capacity(), size_of::<String>())?,
            )?;
            let mut agent_bytes = 0;
            for agent in &read.agents {
                text(agent, 1, 1024, work)?;
                bytes = add(bytes, agent.capacity())?;
                agent_bytes = add(agent_bytes, add(agent.len(), size_of::<String>())?)?;
            }
            largest_output = largest_output.max(add(output, multiply(agent_bytes, 2)?)?);
        }
    }
    let input = bytes;
    // At most 8 examples + 10 link ends + 5 withdrawals + 3 read citations.
    // Original borrowed input, concrete output allocations and map/sort scratch
    // coexist. Sources are not re-read and read rows are not fingerprinted.
    bytes = add(bytes, multiply(largest_output, 26)?)?;
    bytes = add(bytes, multiply(largest_key, 8)?)?;
    bytes = add(
        bytes,
        multiply(rows.records.len() + rows.links.len(), 1024)?,
    )?;
    bytes = add(bytes, 64 * 1024)?;
    Ok((input, bytes))
}

pub(super) fn admit(rows: &MemoryRows, work: &Work<'_>) -> Result<()> {
    let (_, total) = measure(rows, work)?;
    work.allocation(total)?;
    Ok(())
}

/// Input's inline `MemoryRows` header plus every owned heap capacity, once.
/// No sorting, map, citation or final `MemoryFacts` allocation is included.
pub(in super::super) fn input_bytes(rows: &MemoryRows, work: &Work<'_>) -> Result<usize> {
    let (input, _) = measure(rows, work)?;
    work.allocation(input)?;
    Ok(input)
}

fn cited(value: &CitedRecord, work: &Work<'_>) -> Result<usize> {
    work.check()?;
    let mut bytes = 0;
    for value in [
        &value.source_id,
        &value.node,
        &value.record_id,
        &value.kind,
        &value.statement,
        &value.saved_at,
    ] {
        bytes = add(bytes, value.capacity())?;
    }
    for value in [&value.project, &value.agent].into_iter().flatten() {
        bytes = add(bytes, value.capacity())?;
    }
    if let Some(value) = &value.evidence {
        for value in [
            &value.source_id,
            &value.chat_id,
            &value.message_id,
            &value.quote,
        ] {
            bytes = add(bytes, value.capacity())?;
        }
    }
    Ok(bytes)
}

/// Owned heap only: the Context's inline header already contains `MemoryFacts`.
/// `MemoryRows` and other borrowed input are deliberately charged separately.
pub(in super::super) fn retained_bytes(value: &MemoryFacts, work: &Work<'_>) -> Result<usize> {
    work.check()?;
    let mut bytes = multiply(value.settled.capacity(), size_of::<SettledProject>())?;
    bytes = add(
        bytes,
        multiply(value.changed_mind.capacity(), size_of::<ChangedMind>())?,
    )?;
    bytes = add(
        bytes,
        multiply(value.ended.capacity(), size_of::<EndedRecord>())?,
    )?;
    for settled in &value.settled {
        bytes = add(bytes, settled.name.as_ref().map_or(0, String::capacity))?;
        bytes = add(bytes, cited(&settled.example, work)?)?;
    }
    for change in &value.changed_mind {
        bytes = add(bytes, cited(&change.was, work)?)?;
        bytes = add(bytes, cited(&change.now, work)?)?;
        bytes = add(bytes, change.changed_at.capacity())?;
    }
    for ended in &value.ended {
        bytes = add(bytes, cited(&ended.record, work)?)?;
        bytes = add(bytes, ended.ended_at.capacity())?;
    }
    if let Some(reads) = &value.leaned_on {
        bytes = add(bytes, multiply(reads.capacity(), size_of::<LeanedOn>())?)?;
        for read in reads {
            bytes = add(bytes, cited(&read.record, work)?)?;
            bytes = add(
                bytes,
                multiply(read.agents.capacity(), size_of::<String>())?,
            )?;
            for agent in &read.agents {
                bytes = add(bytes, agent.capacity())?;
            }
        }
    }
    work.allocation(bytes)?;
    Ok(bytes)
}

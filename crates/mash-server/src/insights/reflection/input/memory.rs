//! Uploaded memory is checked against its real wire schema, then discarded.
use super::{Result, Work, field, invalid, optional, parsed, parsed_fields, required};
use crate::insights::chart_metadata::objects::Fields;
use serde_json::value::RawValue;

fn names(fields: &Fields<'_>, allowed: &[&str], work: &Work<'_>) -> Result<()> {
    for name in fields.0.keys() {
        work.check()?;
        if !allowed.contains(&name.as_str()) {
            return Err(invalid());
        }
    }
    Ok(())
}
fn text(raw: &RawValue, min: usize, max: usize, work: &Work<'_>) -> Result<()> {
    let value: String = parsed(raw)?;
    let mut count = 0;
    for (index, _) in value.chars().enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        count = index + 1;
        if count > max {
            return Err(invalid());
        }
    }
    if count < min {
        return Err(invalid());
    }
    Ok(())
}
fn strings(
    fields: &Fields<'_>,
    required_names: &[&str],
    optional_names: &[&str],
    min: usize,
    max: usize,
    work: &Work<'_>,
) -> Result<()> {
    for name in required_names {
        text(field(fields, name).ok_or_else(invalid)?, min, max, work)?;
    }
    for name in optional_names {
        if let Some(raw) = field(fields, name) {
            text(raw, min, max, work)?;
        }
    }
    Ok(())
}
fn rows(raw: &RawValue, max: usize) -> Result<Vec<&RawValue>> {
    let rows: Vec<&RawValue> = parsed(raw)?;
    if rows.len() > max {
        return Err(invalid());
    }
    Ok(rows)
}
fn row(raw: &RawValue, work: &Work<'_>) -> Result<()> {
    let fields = parsed_fields(raw)?;
    names(
        &fields,
        &[
            "source_id",
            "node",
            "id",
            "revision",
            "kind",
            "body",
            "state",
            "review",
            "project",
            "project_key",
            "project_name",
            "agent",
            "first_saved_at",
            "ended_at",
            "evidence",
        ],
        work,
    )?;
    strings(
        &fields,
        &["source_id", "node", "id", "kind"],
        &["state", "review", "agent"],
        1,
        1024,
        work,
    )?;
    strings(
        &fields,
        &["body"],
        &["project", "project_key", "project_name"],
        0,
        65536,
        work,
    )?;
    let revision: i64 = required(&fields, "revision")?;
    if revision < 1 {
        return Err(invalid());
    }
    let _: i64 = required(&fields, "first_saved_at")?;
    let _: Option<i64> = optional(&fields, "ended_at")?;
    if let Some(raw) = field(&fields, "evidence") {
        let evidence = parsed_fields(raw)?;
        names(&evidence, &["chat_id", "message_id", "quote"], work)?;
        strings(&evidence, &["chat_id", "message_id"], &[], 1, 1024, work)?;
        strings(&evidence, &["quote"], &[], 0, 65536, work)?;
    }
    Ok(())
}

pub(in crate::insights::reflection) fn validate(raw: &RawValue, work: &Work<'_>) -> Result<()> {
    let fields = parsed_fields(raw)?;
    names(&fields, &["records", "links", "reads"], work)?;
    for raw in rows(field(&fields, "records").ok_or_else(invalid)?, 2000)? {
        work.check()?;
        row(raw, work)?;
    }
    for raw in rows(field(&fields, "links").ok_or_else(invalid)?, 2000)? {
        work.check()?;
        let link = parsed_fields(raw)?;
        names(
            &link,
            &["source_id", "record_id", "target_id", "linked_at"],
            work,
        )?;
        strings(
            &link,
            &["source_id", "record_id", "target_id"],
            &[],
            1,
            1024,
            work,
        )?;
        let _: i64 = required(&link, "linked_at")?;
    }
    if let Some(raw) = field(&fields, "reads") {
        for raw in rows(raw, 100)? {
            work.check()?;
            let read = parsed_fields(raw)?;
            names(&read, &["record", "asked", "agents"], work)?;
            row(field(&read, "record").ok_or_else(invalid)?, work)?;
            let asked: i64 = required(&read, "asked")?;
            if asked < 1 {
                return Err(invalid());
            }
            for agent in rows(field(&read, "agents").ok_or_else(invalid)?, 64)? {
                text(agent, 1, 1024, work)?;
            }
        }
    }
    Ok(())
}

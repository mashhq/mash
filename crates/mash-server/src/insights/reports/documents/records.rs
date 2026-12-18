//! Known nested records are maps with unique keys; parameter dictionaries stay dictionaries.
use super::{Result, Work, invalid};
use crate::insights::chart_metadata::objects::Fields;
use serde_json::value::RawValue;

#[derive(Clone, Copy)]
enum Kind {
    Action,
    Definition,
    Section,
    ChartDefinition,
    Analysis,
    Selection,
    Controls,
    Presentation,
    Leaf,
}

fn fields<'a>(raw: &'a RawValue, work: &Work<'_>) -> Result<Fields<'a>> {
    work.check()?;
    serde_json::from_str(raw.get())
        .map_err(|_| invalid("Document records must be objects with unique fields."))
}

fn one(values: &Fields<'_>, key: &str, kind: Kind, work: &Work<'_>) -> Result<()> {
    if let Some(raw) = values.0.get(key)
        && raw.get() != "null"
    {
        record(raw, kind, work)?;
    }
    Ok(())
}

fn many(values: &Fields<'_>, key: &str, kind: Kind, work: &Work<'_>) -> Result<()> {
    if let Some(raw) = values.0.get(key)
        && raw.get() != "null"
    {
        let rows: Vec<&RawValue> = serde_json::from_str(raw.get())
            .map_err(|_| invalid("Document record lists require arrays."))?;
        for row in rows {
            record(row, kind, work)?;
        }
    }
    Ok(())
}

pub(super) fn envelope(raw: &RawValue, work: &Work<'_>) -> Result<()> {
    let values = fields(raw, work)?;
    one(&values, "request", Kind::Action, work)
}

pub(super) fn definition(raw: &RawValue, work: &Work<'_>) -> Result<()> {
    record(raw, Kind::Definition, work)
}

fn record(raw: &RawValue, kind: Kind, work: &Work<'_>) -> Result<()> {
    let values = fields(raw, work)?;
    match kind {
        Kind::Action => {
            one(&values, "definition", Kind::Definition, work)?;
            one(&values, "preset", Kind::Leaf, work)?;
        }
        Kind::Definition => {
            one(&values, "scope", Kind::Leaf, work)?;
            one(&values, "period", Kind::Leaf, work)?;
            many(&values, "sections", Kind::Section, work)?;
        }
        Kind::Section => one(&values, "definition", Kind::ChartDefinition, work)?,
        Kind::ChartDefinition => {
            one(&values, "selection", Kind::Selection, work)?;
            one(&values, "period", Kind::Leaf, work)?;
            one(&values, "chart", Kind::Leaf, work)?;
            one(&values, "analysis", Kind::Analysis, work)?;
            one(&values, "analysis_presentation", Kind::Presentation, work)?;
        }
        Kind::Analysis => {
            one(&values, "selection", Kind::Selection, work)?;
            for key in ["limits", "embeddings", "timeline"] {
                one(&values, key, Kind::Leaf, work)?;
            }
            one(&values, "controls", Kind::Controls, work)?;
        }
        Kind::Selection => {
            many(&values, "chats", Kind::Leaf, work)?;
            many(&values, "turns", Kind::Leaf, work)?;
        }
        Kind::Controls => {
            one(&values, "focus", Kind::Leaf, work)?;
            one(&values, "qualification", Kind::Leaf, work)?;
            many(&values, "categories", Kind::Leaf, work)?;
        }
        Kind::Presentation => {
            many(&values, "labels", Kind::Leaf, work)?;
            many(&values, "word_colors", Kind::Leaf, work)?;
        }
        Kind::Leaf => {}
    }
    Ok(())
}

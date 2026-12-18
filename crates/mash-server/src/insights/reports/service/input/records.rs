//! Record positions are unique-key maps; parameter/software dictionaries remain maps.
use super::{Error, Result, Work};
use crate::insights::chart_metadata::objects::Fields;
use serde_json::value::RawValue;

#[derive(Clone, Copy)]
enum Kind {
    Action,
    Definition,
    Query,
    Options,
    Selection,
    Controls,
    Presentation,
    Batch,
    Leaf,
}

fn one(fields: &Fields<'_>, key: &str, kind: Kind, work: &Work<'_>) -> Result<()> {
    if let Some(raw) = fields.0.get(key).filter(|raw| raw.get() != "null") {
        record(raw, kind, work)?;
    }
    Ok(())
}
fn many(fields: &Fields<'_>, key: &str, kind: Kind, work: &Work<'_>) -> Result<()> {
    if let Some(raw) = fields.0.get(key).filter(|raw| raw.get() != "null") {
        let rows: Vec<&RawValue> =
            serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
        for row in rows {
            record(row, kind, work)?;
        }
    }
    Ok(())
}
pub(super) fn envelope(fields: &Fields<'_>, work: &Work<'_>) -> Result<()> {
    one(fields, "request", Kind::Action, work)?;
    one(fields, "resolved_query", Kind::Query, work)?;
    one(fields, "resolved_analysis", Kind::Options, work)?;
    one(fields, "embedding_batch", Kind::Batch, work)
}
fn record(raw: &RawValue, kind: Kind, work: &Work<'_>) -> Result<()> {
    work.check()?;
    let fields = serde_json::from_str(raw.get()).map_err(|_| Error::InvalidRequest)?;
    match kind {
        Kind::Action => one(&fields, "definition", Kind::Definition, work)?,
        Kind::Definition => {
            one(&fields, "analysis", Kind::Options, work)?;
            one(&fields, "analysis_presentation", Kind::Presentation, work)?;
            one(&fields, "selection", Kind::Selection, work)?;
            one(&fields, "chart", Kind::Leaf, work)?;
            one(&fields, "period", Kind::Leaf, work)?;
        }
        Kind::Query => {
            one(&fields, "selection", Kind::Selection, work)?;
            one(&fields, "chart", Kind::Leaf, work)?;
            one(&fields, "limits", Kind::Leaf, work)?;
        }
        Kind::Options => {
            one(&fields, "selection", Kind::Selection, work)?;
            one(&fields, "controls", Kind::Controls, work)?;
            for key in ["embeddings", "timeline", "limits"] {
                one(&fields, key, Kind::Leaf, work)?;
            }
        }
        Kind::Selection => {
            many(&fields, "chats", Kind::Leaf, work)?;
            many(&fields, "turns", Kind::Leaf, work)?;
        }
        Kind::Controls => {
            for key in ["focus", "qualification"] {
                one(&fields, key, Kind::Leaf, work)?;
            }
            many(&fields, "categories", Kind::Leaf, work)?;
        }
        Kind::Presentation => {
            many(&fields, "labels", Kind::Leaf, work)?;
            many(&fields, "word_colors", Kind::Leaf, work)?;
        }
        Kind::Batch => many(&fields, "vectors", Kind::Leaf, work)?,
        Kind::Leaf => {}
    }
    Ok(())
}

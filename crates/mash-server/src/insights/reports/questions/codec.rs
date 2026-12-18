//! Strict saved/ingress record guard; shared response DTOs remain additive.
use super::{Action, Error, Result, SavedQuestion, Work, files, retained_bytes, validate_question};
use crate::insights::chart_metadata::objects::Fields;
use serde_json::value::RawValue;

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    List,
    Save,
    Delete,
}

/// The caller retains/admitted the surrounding owned raw request capacity.
/// Only four known retired fields are discarded, without executing a plan.
pub(in crate::insights) fn decode(raw: &RawValue, work: &Work<'_>) -> Result<SavedQuestion> {
    files::decode_bytes(raw.get().as_bytes(), raw.get().len(), work)?;
    let fields: Fields<'_> = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
    for key in fields.0.keys() {
        work.check()?;
        if !matches!(
            key.as_str(),
            "format_version"
                | "id"
                | "phrasings"
                | "saved_at"
                | "saved_by"
                | "phrasing_digests"
                | "interpretation"
                | "steps"
                | "shape"
        ) {
            return Err(invalid());
        }
    }
    drop(fields);
    let value = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
    validate_question(&value, work)?;
    work.allocation(
        raw.get()
            .len()
            .saturating_add(retained_bytes(&value, work)?),
    )?;
    Ok(value)
}

fn invalid() -> Error {
    Error::InvalidReport("A saved question cannot be read.")
}

/// Strict released action object, before opening any directory. The outer
/// operation/authentication envelope belongs to the service caller.
pub(in crate::insights) fn decode_action(raw: &RawValue, work: &Work<'_>) -> Result<Action> {
    files::decode_bytes(raw.get().as_bytes(), raw.get().len(), work)?;
    let fields: Fields<'_> = serde_json::from_str(raw.get()).map_err(|_| invalid())?;
    let kind: Kind = serde_json::from_str(fields.0.get("action").ok_or_else(invalid)?.get())
        .map_err(|_| invalid())?;
    for key in fields.0.keys() {
        work.check()?;
        let allowed = key == "action"
            || match kind {
                Kind::List => false,
                Kind::Save => key == "question",
                Kind::Delete => key == "id",
            };
        if !allowed {
            return Err(invalid());
        }
    }
    let action = match kind {
        Kind::List => Action::List,
        Kind::Save => Action::Save {
            question: Box::new(decode(fields.0.get("question").ok_or_else(invalid)?, work)?),
        },
        Kind::Delete => Action::Delete {
            id: serde_json::from_str(fields.0.get("id").ok_or_else(invalid)?.get())
                .map_err(|_| invalid())?,
        },
    };
    drop(fields);
    super::validate(&action, work)?;
    work.allocation(
        raw.get()
            .len()
            .saturating_add(super::request_bytes(&action, work)?),
    )?;
    Ok(action)
}

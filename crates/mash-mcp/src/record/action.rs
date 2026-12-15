//! Which of the record tool's fields each action takes.
use super::{BODY, DETAILS, names_a_record};
use mash_model::AppError;
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Create,
    Revise,
    Supersede,
    Confirm,
    Link,
    Forget,
    Review,
}

impl Action {
    const fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Revise => "revise",
            Self::Supersede => "supersede",
            Self::Confirm => "confirm",
            Self::Link => "link",
            Self::Forget => "forget",
            Self::Review => "review",
        }
    }

    /// The tool's own fields an action takes, beside `operation_id`,
    /// `action` and, for create, revise and supersede, the record fields.
    const fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Create => &["scope", "evidence", "on_duplicate"],
            Self::Revise | Self::Supersede => &["expected", "scope", "evidence"],
            Self::Confirm => &["expected", "evidence"],
            Self::Link => &["expected", "target", "relation"],
            Self::Forget => &["expected"],
            Self::Review => &["expected", "node_id", "decision", "target", "evidence"],
        }
    }

    pub(super) const fn takes_a_record(self) -> bool {
        matches!(self, Self::Create | Self::Revise | Self::Supersede)
    }
}

/// Refuses a field the action does not take, naming only fields the caller
/// can see, before the typed models would name their own.
pub(super) fn only_what(action: Action, change: &Map<String, Value>) -> Result<(), AppError> {
    if !action.takes_a_record() && names_a_record(change) {
        return Err(AppError::usage(
            "record: statement, kind, state and the other record fields apply only to create, revise and supersede",
        ));
    }
    let fields = action.fields();
    let unexpected = change.keys().find(|name| {
        name.as_str() != "action"
            && !fields.contains(&name.as_str())
            && !BODY.contains(&name.as_str())
            && !DETAILS.contains(&name.as_str())
    });
    match unexpected {
        Some(name) => {
            let record = if action.takes_a_record() {
                " and the record fields"
            } else {
                ""
            };
            Err(AppError::usage(format!(
                "record: {} does not take {name}; it takes operation_id, {}{record}",
                action.name(),
                fields.join(", ")
            )))
        }
        None => Ok(()),
    }
}

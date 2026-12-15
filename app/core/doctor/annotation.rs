//! Background annotation, when the service runs it for this group: paused
//! by the service after a failure every request would meet, or waiting for
//! the person to approve its version, each with where to act; otherwise
//! where it stands.
use super::{Check, Finding, State};
use crate::core::inspection::BackgroundAnnotation;
use crate::shared::protocol::annotations::background::{PausedBy, State as Stands};

/// Where the person decides about background annotation.
const SETTINGS: &str = "Open the dashboard's Settings, Mashy, Background annotation";

/// Background annotation's finding, when the service runs it.
pub(super) fn findings(status: &crate::core::models::StatusResponse) -> Option<Finding> {
    status.background_annotation.as_ref().map(finding)
}

fn finding(background: &BackgroundAnnotation) -> Finding {
    match (background.state, background.paused_by) {
        (Stands::Paused, Some(PausedBy::Service)) => Finding::found(
            Check::Annotation,
            State::Warning,
            "The service paused background annotation.",
        )
        .cause(
            background
                .reason
                .clone()
                .unwrap_or_else(|| "The model service refused its requests.".to_owned()),
        )
        .repair(format!(
            "Fix the model service's key, credit or limit, then resume it: {SETTINGS}, Resume."
        )),
        (Stands::Unapproved, _) => Finding::found(
            Check::Annotation,
            State::Warning,
            "Background annotation is on but sends nothing until you approve its estimate.",
        )
        .cause("It is new, or its model or prompt changed since you approved it.")
        .repair(format!("{SETTINGS}, Review the estimate.")),
        _ => Finding::ok(Check::Annotation, background.line()),
    }
}

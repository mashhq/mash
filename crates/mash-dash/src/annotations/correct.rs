//! The person's correction of a chat's notes: change the outcome or the
//! goal's category, remove a friction moment or a choice, or mark the notes
//! wrong. Like a memory review it is a typed decision about the notes as the
//! page read them, never text; a POST held to the request's own origin,
//! behind sign-in, and accepted on the machine itself or from a dashboard
//! started with a services configuration. The page states the notes'
//! revision; notes that changed since are refused and nothing is tried
//! again. The dashboard relays it with its machine credential, and the
//! service writes the correction and its receipt in one transaction, so a
//! request repeated with the same operation ID answers with what was
//! stored. No model is called.
use super::{answered, decides, refusal, relay};
use crate::{AppError, Dash};
use axum::extract::{State, rejection::JsonRejection};
use axum::http::StatusCode;
use axum::response::Response;
use mash_app::core::annotations as annotate;
use mash_app::shared::protocol::annotations::{Correct, Correction};
use std::sync::Arc;

/// What the browser sends: the chat, the notes' revision as the page showed
/// them, and the decision.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotateCorrection")]
pub(super) struct Decision {
    /// Made once for a click and sent again unchanged after an unknown
    /// outcome, so the same correction is never written twice.
    operation_id: String,
    id: String,
    node: String,
    /// The notes' `revision` the page read.
    revision: String,
    correction: Correction,
}

pub(super) async fn correct(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Decision>, JsonRejection>,
) -> Response {
    if !decides(&state) {
        return refusal(
            StatusCode::FORBIDDEN,
            &AppError::configuration(
                "notes can be corrected on the machine itself, or from a dashboard started with a services configuration",
            ),
        );
    }
    let Ok(axum::Json(decision)) = input else {
        return refusal(
            StatusCode::BAD_REQUEST,
            &AppError::usage("invalid correction"),
        );
    };
    if decision.id.is_empty() || decision.id.len() > 4096 || decision.operation_id.is_empty() {
        return refusal(
            StatusCode::BAD_REQUEST,
            &AppError::usage("invalid correction"),
        );
    }
    answered(
        relay(
            &state,
            annotate::Request::Correct(Correct {
                operation_id: decision.operation_id,
                node_id: decision.node,
                chat_id: decision.id,
                revision: decision.revision,
                correction: decision.correction,
            }),
        )
        .await,
    )
}

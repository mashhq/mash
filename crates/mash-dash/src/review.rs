//! The "Needs you" queue and the one change the dashboard makes to memory:
//! the person's review of a queued record.
//!
//! Every other history route only reads. A review is a typed, revision-bound
//! decision (keep, withdraw, this one holds, both hold, still holds) about
//! the record as the page showed it; it never carries record text, evidence
//! or a chat. Like a settings change it is a POST held to the request's own
//! origin, behind sign-in, and accepted on the machine itself or from a
//! dashboard started with a services configuration. The request states the
//! record's revision and the queue's: a page that is out of date is refused
//! and nothing is tried again. The service writes the review and its receipt
//! in one transaction under the dashboard's machine credential, so a request
//! repeated with the same operation ID answers with what was stored.
use std::sync::Arc;

use aide::axum::ApiRouter;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mash_model::AppError;

use super::{Dash, Operation, Request, core, json_result};
use crate::records::{self, queue, review};

const QUEUE: &str = "/api/records/queue";
const REVIEW: &str = "/api/records/review";

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use super::contract::{changes, reads};
    use aide::axum::routing::{get_with, post_with};
    router
        .api_route(
            QUEUE,
            get_with(
                read,
                reads::<Queue>(QUEUE, "The memories that need the person, each with why."),
            ),
        )
        .api_route(
            REVIEW,
            post_with(
                decide,
                changes::<records::Receipt>(
                    REVIEW,
                    "Record the person's decision about a queued memory.",
                ),
            ),
        )
}

#[derive(serde::Deserialize, Default, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct QueueParams {
    /// Only how many there are, without the records.
    count: bool,
}

/// The queue, and whether this dashboard takes a review of what is in it.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReviewQueue")]
struct Queue {
    #[serde(flatten)]
    queue: queue::Response,
    reviewable: bool,
}

fn reviewable(state: &Dash) -> bool {
    state.loopback || state.services.managed()
}

async fn queued(state: &Dash, count_only: bool) -> Result<queue::Response, AppError> {
    let operation = Operation::RecordQueue(queue::Request { count_only });
    let request = Request {
        paths: state.paths.clone(),
        operation,
    };
    match core::execute(request).await? {
        core::Response::RecordQueue(queue) => Ok(queue),
        _ => Err(AppError::internal("read the review queue")),
    }
}

/// The "Needs you" queue. Reading it changes no record.
async fn read(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(params): axum::extract::Query<QueueParams>,
) -> Response {
    match queued(&state, params.count).await {
        Ok(mut queue) => {
            // Each queued record with the topic icon the page draws it with.
            let entries = queue.items.iter_mut().flat_map(|item| &mut item.records);
            let mut records: Vec<_> = entries.map(|entry| &mut entry.record).collect();
            core::icons::draw(&state.paths, &mut records).await;
            axum::Json(Queue {
                queue,
                reviewable: reviewable(&state),
            })
            .into_response()
        }
        Err(error) => json_result(Err(error)),
    }
}

/// What the browser sends: the record and the queue as the page showed them,
/// and the decision. Where it was decided is not the browser's to say.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReviewDecision")]
struct Decision {
    /// Made once for a click and sent again unchanged after an unknown
    /// outcome, so the same decision is never recorded twice.
    operation_id: String,
    record: review::Target,
    action: review::Action,
    /// For `holds` and `both_hold`: the other record of the pair, with its
    /// machine.
    #[serde(default)]
    related: Option<review::Target>,
    /// The `queue_revision` the page read.
    queue_revision: String,
}

fn refusal(status: StatusCode, error: &AppError) -> Response {
    (
        status,
        axum::Json(serde_json::json!({ "error": error.error })),
    )
        .into_response()
}

async fn decide(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Decision>, JsonRejection>,
) -> Response {
    if !reviewable(&state) {
        return refusal(
            StatusCode::FORBIDDEN,
            &AppError::configuration(
                "memory can be reviewed on the machine itself, or from a dashboard started with a services configuration",
            ),
        );
    }
    let Ok(axum::Json(decision)) = input else {
        return refusal(
            StatusCode::BAD_REQUEST,
            &AppError::usage("invalid memory review"),
        );
    };
    // The page must be looking at the queue as it is. The service checks the
    // record's own revision again inside the transaction that writes.
    match queued(&state, true).await {
        Ok(queue) if queue.queue_revision == decision.queue_revision => {}
        Ok(_) => {
            return refusal(
                StatusCode::CONFLICT,
                &records::conflict(
                    "what needs you changed since this page read it; nothing was changed",
                ),
            );
        }
        Err(error) => return json_result(Err(error)),
    }
    let operation = Operation::RecordReview(review::Request {
        operation_id: decision.operation_id,
        record: decision.record,
        action: decision.action,
        related: decision.related,
        via: review::Via::Dashboard,
        evidence: Vec::new(),
    });
    let request = Request {
        paths: state.paths.clone(),
        operation,
    };
    match core::execute(request).await {
        Err(error) if error.error.kind == crate::ErrorKind::Conflict => {
            refusal(StatusCode::CONFLICT, &error)
        }
        result => json_result(result),
    }
}

//! Background annotation in the dashboard: its state with the queue and
//! spend, the estimate the person approves a version against, and their
//! decisions (approve, pause, resume, leave a project, agent or chat out,
//! take that back). A decision is typed, never a command; a POST held to
//! the request's own origin, behind sign-in, and accepted where the
//! person's decisions are. The service does the work, with the model
//! service and limits its own configuration names; the dashboard relays
//! with its machine credential and calls no model.
use super::{answered, decides, refusal, relay};
use crate::{AppError, Dash};
use axum::extract::{State, rejection::JsonRejection};
use axum::http::StatusCode;
use axum::response::Response;
use mash_app::core::annotations as annotate;
use mash_app::shared::protocol::annotations::background::{Change, Estimate, Request, Status};
use std::sync::Arc;

const STATUS: &str = "/api/annotations/background";
const ESTIMATE: &str = "/api/annotations/background/estimate";
const CHANGE: &str = "/api/annotations/background/change";

pub(super) fn routes(router: aide::axum::ApiRouter<Arc<Dash>>) -> aide::axum::ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    use aide::axum::routing::{get_with, post_with};
    router
        .api_route(
            STATUS,
            get_with(
                status,
                reads::<Status>(
                    STATUS,
                    "Background annotation: whether it runs, the chats it is sending and has left, its spend today and this month against its limits, and what is left out.",
                ),
            ),
        )
        .api_route(
            ESTIMATE,
            post_with(
                estimate,
                changes::<Estimate>(
                    ESTIMATE,
                    "What keeping every chat annotated with this version would send and cost, and how many days of the daily limit it takes; nothing is sent. Reads only.",
                ),
            ),
        )
        .api_route(
            CHANGE,
            post_with(
                change,
                changes::<Status>(
                    CHANGE,
                    "The person's decision: approve this version against its estimate's token, pause, resume, or leave a project, agent or chat out or take that back. Refused when the estimate no longer holds.",
                ),
            ),
        )
}

async fn status(State(state): State<Arc<Dash>>) -> Response {
    answered(relay(&state, annotate::Request::Background).await)
}

async fn estimate(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Request>, JsonRejection>,
) -> Response {
    if input.is_err() {
        return refusal(
            StatusCode::BAD_REQUEST,
            &AppError::usage("an estimate takes an empty request"),
        );
    }
    answered(relay(&state, annotate::Request::BackgroundEstimate).await)
}

async fn change(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Change>, JsonRejection>,
) -> Response {
    if !decides(&state) {
        return refusal(
            StatusCode::FORBIDDEN,
            &AppError::configuration(
                "background annotation is decided on the machine itself, or from a dashboard started with a services configuration",
            ),
        );
    }
    let Ok(axum::Json(change)) = input else {
        return refusal(
            StatusCode::BAD_REQUEST,
            &AppError::usage("invalid background annotation change"),
        );
    };
    answered(relay(&state, annotate::Request::BackgroundChange(change)).await)
}

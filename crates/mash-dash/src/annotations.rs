//! Annotate: the dashboard's controls for the service's annotation of chats.
//!
//! The service does the work, with the model service its own configuration
//! names for the group; the dashboard never calls a model for it and keeps
//! no key for it. It relays, with its machine credential: an estimate for a
//! report's scope and period or for one chat, a run started only against
//! that estimate, the run's progress and its cancellation, and a chat's
//! annotation. A report's chats or chats named one by one (the chat side
//! panel's one, or an evaluation's sample) are estimated alike. Starting,
//! cancelling and the person's corrections of a chat's notes (`correct`) are
//! accepted where the person's decisions are (the machine itself, or a
//! dashboard with a services configuration), held to the request's own
//! origin and behind sign-in like every POST.
use crate::{AppError, Dash, Operation, Request, core, json_result};
use axum::extract::{Query, State, rejection::JsonRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mash_app::core::annotations::{self as annotate, Response as Answer};
use mash_app::core::insights::{documents, reflection};
use mash_app::shared::protocol::annotations::{
    Cancel, ChatAnnotation, ChatRef, ChatRequest, Corrected, Estimate, MAX_RUN, Requester,
    RunStatus, Selection, Start,
};
use std::sync::Arc;

const ESTIMATE: &str = "/api/annotations/estimate";
const START: &str = "/api/annotations/start";
const RUN: &str = "/api/annotations/run";
const CANCEL: &str = "/api/annotations/cancel";
const CHAT: &str = "/api/annotations/chat";
const CORRECT: &str = "/api/annotations/correct";
const TOPICS: &str = "/api/topics";

mod background;
mod correct;

pub(super) fn routes(router: aide::axum::ApiRouter<Arc<Dash>>) -> aide::axum::ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    use aide::axum::routing::{get_with, post_with};
    background::routes(router)
        .api_route(
            ESTIMATE,
            post_with(
                estimate,
                changes::<Estimate>(
                    ESTIMATE,
                    "What annotating a report's chats, or one chat, would send and cost; nothing is sent. Reads only.",
                ),
            ),
        )
        .api_route(
            START,
            post_with(
                start,
                changes::<RunStatus>(
                    START,
                    "Start annotating against an estimate the person confirmed: the service sends each chat once, checks and keeps what passes. Refused when the selection no longer gives that estimate.",
                ),
            ),
        )
        .api_route(
            RUN,
            get_with(
                run,
                reads::<RunStatus>(RUN, "The group's annotation run in progress, else its latest."),
            ),
        )
        .api_route(
            CANCEL,
            post_with(
                cancel,
                changes::<RunStatus>(CANCEL, "Stop a run after the chat it is sending."),
            ),
        )
        .api_route(
            CHAT,
            get_with(
                chat,
                reads::<ChatAnnotation>(CHAT, "One chat's latest annotation, masked."),
            ),
        )
        .api_route(
            TOPICS,
            get_with(
                topics,
                reads::<mash_app::shared::protocol::topics::Topics>(
                    TOPICS,
                    "The group's topics, grouped from the topic phrases of its chats' annotations, broadest first, masked, with how they stand.",
                ),
            ),
        )
        .api_route(
            CORRECT,
            post_with(
                correct::correct,
                changes::<Corrected>(
                    CORRECT,
                    "The person's correction of a chat's notes as the page read them: a changed outcome or goal, a friction moment or choice removed, or the notes marked wrong. Refused when the notes changed since; calls no model.",
                ),
            ),
        )
}

/// What to annotate: a report's chats in its period, or chats named one by one.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotateRequest")]
struct Annotate {
    #[serde(default)]
    report: Option<Report>,
    /// Chats named one by one, such as the one a chat's side panel shows.
    #[serde(default)]
    chats: Option<Vec<OneChat>>,
    /// Send the chats whose annotation failed before again.
    #[serde(default)]
    retry_failed: bool,
    /// The estimate the person confirmed; only for starting.
    #[serde(default)]
    token: Option<String>,
}

/// A prepared report's scope and the period it was prepared for.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotateReport")]
struct Report {
    scope: documents::Scope,
    period: reflection::Period,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotateChat")]
struct OneChat {
    id: String,
    node: String,
}

impl Annotate {
    fn selection(&self) -> Result<Selection, AppError> {
        match (&self.report, &self.chats) {
            (Some(report), None) => Ok(Selection {
                scope: Some(report.scope.query_scope(&report.period)?),
                nodes: report.scope.nodes.clone(),
                chats: None,
                retry_failed: self.retry_failed,
            }),
            (None, Some(chats))
                if (1..=MAX_RUN).contains(&chats.len())
                    && chats
                        .iter()
                        .all(|chat| !chat.id.is_empty() && chat.id.len() <= 4096) =>
            {
                Ok(Selection {
                    scope: None,
                    nodes: None,
                    chats: Some(
                        chats
                            .iter()
                            .map(|chat| ChatRef {
                                node_id: chat.node.clone(),
                                chat_id: chat.id.clone(),
                            })
                            .collect(),
                    ),
                    retry_failed: self.retry_failed,
                })
            }
            _ => Err(AppError::usage(
                "annotate either a report's chats or between one and 1000 named chats",
            )),
        }
    }
}

/// Where a run may be started or cancelled: where the person's decisions are.
fn decides(state: &Dash) -> bool {
    state.loopback || state.services.managed()
}

fn refusal(status: StatusCode, error: &AppError) -> Response {
    (
        status,
        axum::Json(serde_json::json!({ "error": error.error })),
    )
        .into_response()
}

pub(super) async fn relay(state: &Dash, request: annotate::Request) -> Result<Answer, AppError> {
    match core::execute(Request {
        paths: state.paths.clone(),
        operation: Operation::Annotations(request),
    })
    .await?
    {
        core::Response::Annotations(answer) => Ok(answer),
        _ => Err(AppError::internal("unexpected annotation answer")),
    }
}

fn answered(result: Result<Answer, AppError>) -> Response {
    match result {
        Ok(Answer::Estimate(estimate)) => axum::Json(estimate).into_response(),
        Ok(Answer::Run(status)) => axum::Json(status).into_response(),
        Ok(Answer::Chat(chat)) => axum::Json(chat).into_response(),
        Ok(Answer::Corrected(corrected)) => axum::Json(corrected).into_response(),
        Ok(Answer::Chapters(chapters)) => axum::Json(chapters).into_response(),
        Ok(Answer::Background(status)) => axum::Json(status).into_response(),
        Ok(Answer::BackgroundEstimate(estimate)) => axum::Json(estimate).into_response(),
        Ok(Answer::Topics(topics)) => axum::Json(topics).into_response(),
        Err(error) if error.error.kind == crate::ErrorKind::Conflict => {
            refusal(StatusCode::CONFLICT, &error)
        }
        Err(error) => json_result(Err(error)),
    }
}

fn read(input: Result<axum::Json<Annotate>, JsonRejection>) -> Option<Annotate> {
    input.ok().map(|axum::Json(input)| input)
}

fn unreadable() -> Response {
    refusal(
        StatusCode::BAD_REQUEST,
        &AppError::usage("invalid annotate request"),
    )
}

async fn estimate(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Annotate>, JsonRejection>,
) -> Response {
    let Some(input) = read(input) else {
        return unreadable();
    };
    match input.selection() {
        Ok(selection) => answered(relay(&state, annotate::Request::Estimate(selection)).await),
        Err(error) => answered(Err(error)),
    }
}

async fn start(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Annotate>, JsonRejection>,
) -> Response {
    if !decides(&state) {
        return refusal(
            StatusCode::FORBIDDEN,
            &AppError::configuration(
                "annotation can be started on the machine itself, or from a dashboard started with a services configuration",
            ),
        );
    }
    let Some(input) = read(input) else {
        return unreadable();
    };
    let Some(token) = input.token.clone() else {
        return answered(Err(AppError::usage("confirm an estimate before starting")));
    };
    match input.selection() {
        Ok(selection) => answered(
            relay(
                &state,
                annotate::Request::Start(Start {
                    selection,
                    token,
                    requested_by: Requester::Person,
                }),
            )
            .await,
        ),
        Err(error) => answered(Err(error)),
    }
}

async fn run(State(state): State<Arc<Dash>>) -> Response {
    answered(relay(&state, annotate::Request::Status).await)
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "AnnotateCancel")]
struct Stop {
    id: String,
}

async fn cancel(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Stop>, JsonRejection>,
) -> Response {
    if !decides(&state) {
        return refusal(
            StatusCode::FORBIDDEN,
            &AppError::configuration("annotation can be cancelled where it can be started"),
        );
    }
    let Ok(axum::Json(stop)) = input else {
        return refusal(
            StatusCode::BAD_REQUEST,
            &AppError::usage("name the run to cancel"),
        );
    };
    answered(relay(&state, annotate::Request::Cancel(Cancel { id: stop.id })).await)
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ChatParams {
    id: String,
    #[serde(default)]
    node: Option<String>,
}

async fn chat(State(state): State<Arc<Dash>>, Query(params): Query<ChatParams>) -> Response {
    if params.id.is_empty() || params.id.len() > 4096 {
        return refusal(StatusCode::BAD_REQUEST, &AppError::usage("name the chat"));
    }
    answered(
        relay(
            &state,
            annotate::Request::Chat(ChatRequest {
                node_id: params.node.unwrap_or_default(),
                chat_id: params.id,
            }),
        )
        .await,
    )
}

async fn topics(State(state): State<Arc<Dash>>) -> Response {
    answered(
        relay(
            &state,
            annotate::Request::Topics(mash_app::shared::protocol::topics::Request::default()),
        )
        .await,
    )
}

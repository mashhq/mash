//! The same report question as a bounded stream. The response owns the
//! work: closing it drops the request, never starts a detached retry, and
//! the plan is kept only after the normal answer path succeeds.
use super::{Answered, Request, allowed, answer};
use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{
        IntoResponse, Response, Sse,
        sse::{Event, KeepAlive},
    },
};
use futures_util::StreamExt;
use mash_app::core::questions::progress::{Progress, Snapshot};
use std::{convert::Infallible, future::Future, sync::Arc, time::Duration};

const PATH: &str = "/api/insights/documents/question/stream";

#[derive(serde::Serialize, schemars::JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
#[schemars(rename = "ReportQuestionEvent")]
enum Update {
    Progress { snapshot: Box<Snapshot> },
    Done { answered: Box<Answered> },
    Failed { message: String },
}

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route(PATH, post_with(handle, crate::contract::changes::<Update>(
        PATH, "Answer a report question with replacement progress snapshots and citation-checked parts, followed by its complete answer or failure. Uses the same consent, scope, revision and spending checks as the question route. No automatic retry.",
    )))
}

async fn handle(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Request>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage("Invalid report question request.")));
    };
    if let Err(error) = allowed(&state, &request) {
        return crate::json_result(Err(error));
    }
    let (progress, snapshots) = Progress::channel();
    let work = async move { answer(&state, request, progress).await };
    let events = updates(work, snapshots)
        .map(|update| Ok::<_, Infallible>(Event::default().json_data(update).unwrap_or_default()));
    Sse::new(events)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response()
}

fn updates(
    work: impl Future<Output = Result<Answered, AppError>>,
    mut snapshots: tokio::sync::watch::Receiver<Snapshot>,
) -> impl futures_util::Stream<Item = Update> {
    async_stream::stream! {
        let initial = snapshots.borrow_and_update().clone();
        yield Update::Progress { snapshot: Box::new(initial) };
        let mut work = std::pin::pin!(work);
        let mut open = true;
        loop {
            tokio::select! {
                result = &mut work => {
                    // The final answer replaces all provisional parts. Errors
                    // also replace them, including failures while keeping a plan.
                    yield match result {
                        Ok(answered) => Update::Done { answered: Box::new(answered) },
                        Err(error) => Update::Failed { message: error.error.message },
                    };
                    break;
                }
                changed = snapshots.changed(), if open => {
                    if changed.is_err() { open = false; continue; }
                    let snapshot = snapshots.borrow_and_update().clone();
                    yield Update::Progress { snapshot: Box::new(snapshot) };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

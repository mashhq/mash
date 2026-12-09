//! The monthly reflection: a period's facts with its saved writeup, and
//! "Generate with Mashy", which has the configured model write one.
//!
//! Generating mirrors the interpretation path: Mashy must be on, the key stays
//! here, the model service is asked once with a bounded prompt and nothing is
//! retried. Its reply is untrusted: Mash fills in what the writeup claims
//! about itself (period, revision, author) and saves it through the same
//! checks as `save_reflection`, which reject any citation the period lacks.
mod model;
#[cfg(test)]
mod tests;

use crate::{AppError, Dash};
use aide::axum::{
    ApiRouter,
    routing::{get_with, post_with},
};
use axum::{
    Json,
    extract::{
        Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    response::{IntoResponse, Response},
};
use mash_app::core::{self, Operation, insights, insights::reflection};
use std::sync::Arc;

const NEEDS_PERIOD: &str = "a reflection needs start, end and tz";
const CHANGES_HERE: &str =
    "reflection changes require a local dashboard or configured services access";

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    router
        .api_route(
            "/api/insights/reflection",
            get_with(
                show,
                reads::<reflection::Reflection>(
                    "/api/insights/reflection",
                    "A period's measured facts with its saved reflection writeup, current or stale. With no Mash Insights runtime it fails with recommended_action \"insights install\".",
                ),
            ),
        )
        .api_route(
            "/api/insights/reflection/generate",
            post_with(
                generate_route,
                changes::<reflection::Reflection>(
                    "/api/insights/reflection/generate",
                    "Have Mashy write and save the period's reflection: one request to the configured model service, never retried, checked like save_reflection. Answers like the reflection read. Needs Mashy on, and beyond loopback a services configuration.",
                ),
            ),
        )
}

/// The period a reflection covers, as the page names it.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReflectionPeriodRequest")]
struct Period {
    /// Inclusive start, RFC 3339 with an offset.
    start: String,
    /// Exclusive end, RFC 3339 with an offset.
    end: String,
    /// The IANA time zone local days and hours are counted in.
    tz: String,
}

async fn show(
    State(state): State<Arc<Dash>>,
    input: Result<Query<Period>, QueryRejection>,
) -> Response {
    let Ok(Query(period)) = input else {
        return crate::json_result(Err(AppError::usage(NEEDS_PERIOD)));
    };
    answer(read(&state, period).await)
}

async fn generate_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Period>, JsonRejection>,
) -> Response {
    let Ok(Json(period)) = input else {
        return crate::json_result(Err(AppError::usage(NEEDS_PERIOD)));
    };
    answer(generate(&state, period).await)
}

fn answer(result: Result<reflection::Reflection, AppError>) -> Response {
    match result {
        Ok(reflection) => Json(reflection).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn read(state: &Dash, period: Period) -> Result<reflection::Reflection, AppError> {
    let request = insights::analysis::Options {
        selection: insights::analysis::Selection {
            start: Some(period.start),
            end: Some(period.end),
            ..insights::analysis::Selection::default()
        },
        time_zone: Some(period.tz),
        ..insights::analysis::Options::reflection()
    };
    let answer = execute(
        state,
        insights::Request::Analysis(insights::analysis::Query {
            nodes: None,
            request,
        }),
    )
    .await?;
    match answer {
        insights::Response::Analysis(result) => match *result {
            insights::analysis::Result::ReflectionResult(reflection) => Ok(*reflection),
            _ => Err(unexpected()),
        },
        _ => Err(unexpected()),
    }
}

/// Read the period, have the model write it once, and keep what passes.
async fn generate(state: &Dash, period: Period) -> Result<reflection::Reflection, AppError> {
    if !state.loopback && !state.services.managed() {
        return Err(AppError::configuration(CHANGES_HERE));
    }
    let _permit = super::interpret::permit(state)?;
    let (_, assistant, token) = super::interpret::assistant(state).await?;
    let current = read(state, period).await?;
    if current.context.read.chats == 0 {
        return Err(AppError::usage(
            "This period has no chats to reflect on, so Mashy was not asked.",
        ));
    }
    let draft = model::write(&assistant, &token, &current.context).await?;
    let writeup = draft.into_writeup(&current.context, &assistant.model, &now());
    let saved = execute(
        state,
        insights::Request::ReflectionSave(Box::new(reflection::Save {
            nodes: None,
            writeup: Box::new(writeup),
        })),
    )
    .await
    .map_err(rejected)?;
    match saved {
        insights::Response::Reflection(reflection) => Ok(*reflection),
        _ => Err(unexpected()),
    }
}

async fn execute(state: &Dash, request: insights::Request) -> Result<insights::Response, AppError> {
    match core::execute(core::Request {
        paths: state.paths.clone(),
        operation: Operation::Analytics(request),
    })
    .await?
    {
        core::Response::Analytics(answer) => Ok(answer),
        _ => Err(unexpected()),
    }
}

/// A writeup Mash's checks turned down is the model's mistake, not the
/// reader's: say so, and that it was not tried again.
fn rejected(mut error: AppError) -> AppError {
    if error.error.message.contains("invalid_writeup") {
        error.error.message = format!(
            "Mashy's reflection did not pass Mash's checks, so it was not saved and not retried: {}",
            error.error.message
        );
    }
    error
}

fn unexpected() -> AppError {
    AppError::internal("unexpected reflection answer")
}

/// Now, in RFC 3339 to the second.
fn now() -> String {
    jiff::Timestamp::now()
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

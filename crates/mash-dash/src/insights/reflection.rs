//! Read-only legacy reflection facts. Report sections own all generation.
mod areas;
mod decisions;
mod model;
mod schema;
mod scoring;
pub(super) mod section;
#[cfg(test)]
mod tests;
mod topics;
mod writing;

pub(crate) use writing::Writings;

use crate::{AppError, Dash};
use aide::axum::{ApiRouter, routing::get_with};
use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
    response::{IntoResponse, Response},
};
use mash_app::core::{self, Operation, insights, insights::reflection};
use std::sync::Arc;

const NEEDS_PERIOD: &str = "a reflection needs start, end and tz";

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::reads;
    router
        .api_route(
            "/api/insights/reflection",
            get_with(
                show,
                reads::<Page>(
                    "/api/insights/reflection",
                    "A period's measured facts with its saved reflection writeup, current or stale. Writing uses the report document endpoints. With no Mash Insights runtime it fails with recommended_action \"insights install\".",
                ),
            ),
        )
        .api_route(
            "/api/insights/time-zone",
            get_with(
                home_time_zone,
                reads::<mash_app::config::HomeTimeZone>(
                    "/api/insights/time-zone",
                    "The home time zone Your month counts months, days and hours in: [analytics] time_zone in this machine's configuration, else the zone this machine is set to, else UTC.",
                ),
            ),
        )
}

/// The period a reflection covers, as the page names it.
#[derive(Clone, serde::Deserialize, schemars::JsonSchema)]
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

/// The reflection, with how its writing stands.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReflectionPage")]
struct Page {
    #[serde(flatten)]
    reflection: reflection::Reflection,
    /// Legacy read has no writer; generation status is read through documents.
    writing: Option<super::documents::writing::Status>,
}

async fn show(
    State(state): State<Arc<Dash>>,
    input: Result<Query<Period>, QueryRejection>,
) -> Response {
    let Ok(Query(period)) = input else {
        return crate::json_result(Err(AppError::usage(NEEDS_PERIOD)));
    };
    match read(&state, period).await {
        Ok(mut reflection) => {
            // The page draws a topic icon on every item: where Mashy chose
            // none, the nearest of the list by the installed model.
            reflection::draw_icons(&state.paths, &mut reflection).await;
            Json(Page {
                reflection,
                writing: None,
            })
            .into_response()
        }
        Err(error) => crate::json_result(Err(error)),
    }
}

/// The zone every device's Your month uses, so a month is the same month
/// wherever it is read.
async fn home_time_zone(State(state): State<Arc<Dash>>) -> Response {
    let path = state.paths.config.clone();
    let zone = tokio::task::spawn_blocking(move || {
        mash_app::config::load(path.as_deref()).map(|config| config.analytics.home_time_zone())
    })
    .await
    .unwrap_or_else(|_| Err(AppError::internal("read the home time zone")));
    match zone {
        Ok(zone) => Json(zone).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn read(state: &Dash, period: Period) -> Result<reflection::Reflection, AppError> {
    let request = insights::analysis::Options {
        selection: insights::analysis::Selection {
            start: Some(period.start),
            end: Some(period.end),
            ..insights::analysis::Options::reflection().selection
        },
        time_zone: Some(period.tz),
        ..insights::analysis::Options::reflection()
    };
    let answer = execute(
        state,
        insights::Request::Analysis(Box::new(insights::analysis::Query {
            nodes: None,
            request,
        })),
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

fn unexpected() -> AppError {
    AppError::internal("unexpected reflection answer")
}

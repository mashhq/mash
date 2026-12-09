//! Insights uses the same optional analytical engine as MCP and the SDK.
mod builder;
mod interpret;
use crate::{AppError, Dash};
use aide::axum::{
    ApiRouter,
    routing::{get_with, post_with},
};
use axum::{
    Json,
    extract::{Query, State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use mash_app::core::{self, Operation, insights};
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    builder::routes(interpret::routes(router))
        .api_route(
            "/api/insights/chats",
            get_with(
                chats,
                reads::<insights::Catalog>(
                    "/api/insights/chats",
                    "Canonical chat identities for selecting analytical history.",
                ),
            ),
        )
        .api_route(
            "/api/insights/analysis",
            post_with(
                analysis,
                changes::<insights::analysis::Result>(
                    "/api/insights/analysis",
                    "Discover themes and related chats from canonical silver dialogue.",
                ),
            ),
        )
        .api_route(
            "/api/insights/reports",
            post_with(
                reports,
                changes::<insights::reports::Reports>(
                    "/api/insights/reports",
                    "Read and manage saved analytical report definitions.",
                ),
            ),
        )
        .api_route(
            "/api/insights/reflection",
            get_with(
                reflection,
                reads::<insights::reflection::Reflection>(
                    "/api/insights/reflection",
                    "A period's measured facts with its saved reflection writeup, current or stale. With no Mash Insights runtime it fails with recommended_action \"insights install\".",
                ),
            ),
        )
        .api_route(
            "/api/insights/status",
            get_with(
                status,
                reads::<insights::Status>(
                    "/api/insights/status",
                    "Availability of the Mash Insights engine.",
                ),
            ),
        )
        .api_route(
            "/api/insights/schema",
            get_with(
                schema,
                reads::<insights::Schema>(
                    "/api/insights/schema",
                    "Documented versioned analytical views.",
                ),
            ),
        )
        .api_route(
            "/api/insights/query",
            post_with(
                query,
                changes::<insights::ResultSet>(
                    "/api/insights/query",
                    "Run bounded read-only SQL over canonical silver.",
                ),
            ),
        )
}

async fn reports(
    State(state): State<Arc<Dash>>,
    input: Result<Json<insights::reports::Action>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(request)) => {
            if request.writes() && !state.loopback && !state.services.managed() {
                return crate::json_result(Err(AppError::configuration(
                    "report changes require a local dashboard or configured services access",
                )));
            }
            run(
                state,
                insights::Request::Report {
                    nodes: None,
                    request,
                },
            )
            .await
        }
        Err(_) => crate::json_result(Err(AppError::usage("invalid report request"))),
    }
}

async fn run(state: Arc<Dash>, request: insights::Request) -> Response {
    crate::json_result(
        core::execute(core::Request {
            paths: state.paths.clone(),
            operation: Operation::Analytics(request),
        })
        .await,
    )
}

async fn status(State(state): State<Arc<Dash>>) -> Response {
    run(state, insights::Request::Status).await
}
async fn schema(State(state): State<Arc<Dash>>) -> Response {
    run(state, insights::Request::Schema).await
}

async fn chats(State(state): State<Arc<Dash>>) -> Response {
    run(state, insights::Request::Catalog { nodes: None }).await
}
async fn query(
    State(state): State<Arc<Dash>>,
    input: Result<Json<insights::Query>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(query)) => run(state, insights::Request::Query(query)).await,
        Err(_) => crate::json_result(Err(AppError::usage("invalid analytical query"))),
    }
}

async fn analysis(
    State(state): State<Arc<Dash>>,
    input: Result<Json<insights::analysis::Query>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(query)) => run(state, insights::Request::Analysis(query)).await,
        Err(_) => crate::json_result(Err(AppError::usage("invalid analysis request"))),
    }
}

/// The period a reflection covers, as the page names it.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct Period {
    /// Inclusive start, RFC 3339 with an offset.
    start: String,
    /// Exclusive end, RFC 3339 with an offset.
    end: String,
    /// The IANA time zone local days and hours are counted in.
    tz: String,
}

async fn reflection(
    State(state): State<Arc<Dash>>,
    input: Result<Query<Period>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Ok(Query(period)) = input else {
        return crate::json_result(Err(AppError::usage("a reflection needs start, end and tz")));
    };
    let request = insights::analysis::Options {
        action: insights::analysis::Action::Reflection,
        selection: insights::analysis::Selection {
            start: Some(period.start),
            end: Some(period.end),
            ..insights::analysis::Selection::default()
        },
        time_zone: Some(period.tz),
        ..insights::analysis::Options::reflection()
    };
    let answer = core::execute(core::Request {
        paths: state.paths.clone(),
        operation: Operation::Analytics(insights::Request::Analysis(insights::analysis::Query {
            nodes: None,
            request,
        })),
    })
    .await;
    match answer {
        Ok(core::Response::Analytics(insights::Response::Analysis(result))) => match *result {
            insights::analysis::Result::ReflectionResult(reflection) => {
                Json(reflection).into_response()
            }
            _ => crate::json_result(Err(AppError::internal("unexpected reflection answer"))),
        },
        Ok(_) => crate::json_result(Err(AppError::internal("unexpected reflection answer"))),
        Err(error) => crate::json_result(Err(error)),
    }
}

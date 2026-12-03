//! Insights uses the same optional analytical engine as MCP and the SDK.
mod interpret;
use crate::{AppError, Dash};
use aide::axum::{
    ApiRouter,
    routing::{get_with, post_with},
};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::Response,
};
use mash_app::core::{self, Operation, insights};
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    interpret::routes(router)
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
            "/api/insights/status",
            get_with(
                status,
                reads::<insights::Status>(
                    "/api/insights/status",
                    "Availability of the optional Mash Insights engine.",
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

#[derive(serde::Deserialize, schemars::JsonSchema)]
struct ReportScope {
    #[serde(default)]
    scope: insights::Scope,
}

async fn reports(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(selection): axum::extract::Query<ReportScope>,
    input: Result<Json<insights::reports::Action>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(request)) => {
            if request.writes() && !state.loopback && !state.services.managed() {
                return crate::json_result(Err(AppError::configuration(
                    "report changes require a local dashboard or configured services access",
                )));
            }
            let scope = if state.shared_only {
                insights::Scope::Shared
            } else {
                selection.scope
            };
            run(state, insights::Request::Report { scope, request }).await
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
    let result = core::execute(core::Request {
        paths: state.paths.clone(),
        operation: Operation::Analytics(insights::Request::Status),
    })
    .await
    .map(|mut response| {
        if let core::Response::Analytics(insights::Response::Status(status)) = &mut response
            && state.shared_only
        {
            status.default_scope = insights::Scope::Shared;
        }
        response
    });
    crate::json_result(result)
}
async fn schema(State(state): State<Arc<Dash>>) -> Response {
    run(state, insights::Request::Schema).await
}

async fn chats(
    State(state): State<Arc<Dash>>,
    axum::extract::Query(selection): axum::extract::Query<ReportScope>,
) -> Response {
    let scope = if state.shared_only {
        insights::Scope::Shared
    } else {
        selection.scope
    };
    run(state, insights::Request::Catalog(scope)).await
}
async fn query(
    State(state): State<Arc<Dash>>,
    input: Result<Json<insights::Query>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(mut query)) => {
            if state.shared_only {
                query.scope = insights::Scope::Shared;
            }
            run(state, insights::Request::Query(query)).await
        }
        Err(_) => crate::json_result(Err(AppError::usage("invalid analytical query"))),
    }
}

async fn analysis(
    State(state): State<Arc<Dash>>,
    input: Result<Json<insights::analysis::Query>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(mut query)) => {
            if state.shared_only {
                query.scope = insights::Scope::Shared;
            }
            run(state, insights::Request::Analysis(query)).await
        }
        Err(_) => crate::json_result(Err(AppError::usage("invalid analysis request"))),
    }
}

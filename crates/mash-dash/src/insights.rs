//! Insights uses the same optional analytical engine as MCP and the SDK.
mod builder;
mod documents;
mod interpret;
mod questions;
mod reflection;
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
pub(crate) use interpret::assistant;
use mash_app::core::{self, Operation, insights};
pub(crate) use reflection::Writings;
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    let router = questions::routes(documents::routes(builder::routes(interpret::routes(
        router,
    ))))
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
                "Discover themes and related chats from canonical dialogue.",
            ),
        ),
    )
    .api_route(
        "/api/insights/topics",
        post_with(
            stored_topics,
            changes::<insights::stored_topics::Result>(
                "/api/insights/topics",
                "Read the selected service-owned dialogue topic hierarchy.",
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
    );
    reflection::routes(router)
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
                    "Run bounded read-only SQL over canonical history.",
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
        Ok(Json(query)) => run(state, insights::Request::Query(Box::new(query))).await,
        Err(_) => crate::json_result(Err(AppError::usage("invalid analytical query"))),
    }
}

async fn analysis(
    State(state): State<Arc<Dash>>,
    input: Result<Json<insights::analysis::Query>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(query)) => run(state, insights::Request::Analysis(Box::new(query))).await,
        Err(_) => crate::json_result(Err(AppError::usage("invalid analysis request"))),
    }
}

async fn stored_topics(
    State(state): State<Arc<Dash>>,
    input: Result<Json<insights::stored_topics::Query>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(query)) => run(state, insights::Request::StoredTopics(Box::new(query))).await,
        Err(_) => crate::json_result(Err(AppError::usage("invalid stored-topic request"))),
    }
}

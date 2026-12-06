//! Structured analytical requests share the same application core as MCP.
use super::{Dash, Json, JsonRejection, Response, State, insights, run};
use aide::axum::{
    ApiRouter,
    routing::{get_with, post_with},
};
use mash_app::analytics::builder;
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    router
        .api_route(
            "/api/insights/builder/catalog",
            get_with(catalog, reads::<builder::Catalog>(
                "/api/insights/builder/catalog",
                "Discover analytical measures, fields, units and supported operations.",
            )),
        )
        .api_route(
            "/api/insights/builder/inspect",
            post_with(inspect, changes::<builder::Inspection>(
                "/api/insights/builder/inspect",
                "Compile an analytical request and inspect its SQL and static advice.",
            )),
        )
        .api_route(
            "/api/insights/builder/query",
            post_with(query, changes::<insights::builder::Response>(
                "/api/insights/builder/query",
                "Execute a structured analytical request with source provenance and measured timing.",
            )),
        )
}

async fn catalog(State(state): State<Arc<Dash>>) -> Response {
    run(state, insights::Request::BuilderCatalog).await
}

async fn inspect(
    State(state): State<Arc<Dash>>,
    input: Result<Json<builder::Request>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(query)) => run(state, insights::Request::BuilderInspect(Box::new(query))).await,
        Err(_) => crate::json_result(Err(crate::AppError::usage(
            "invalid analytical builder request",
        ))),
    }
}

async fn query(
    State(state): State<Arc<Dash>>,
    input: Result<Json<insights::builder::Query>, JsonRejection>,
) -> Response {
    match input {
        Ok(Json(query)) => run(state, insights::Request::BuilderQuery(Box::new(query))).await,
        Err(_) => crate::json_result(Err(crate::AppError::usage(
            "invalid analytical builder request",
        ))),
    }
}

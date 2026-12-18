//! Explicitly consented, source-grounded model assistance for Insights.
#[cfg(test)]
#[path = "interpret/dashboard_tests.rs"]
mod tests;

use crate::{AppError, Dash, config};
use aide::axum::{ApiRouter, routing::post_with};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response as HttpResponse},
};
use mash_app::{
    core::insights::interpret::{Request, Response},
    shared::client::analytics,
};
use std::sync::Arc;

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    router.api_route("/api/insights/interpret", post_with(handle, crate::contract::changes::<Response>(
        "/api/insights/interpret", "Interpret selected canonical dialogue or draft analytical SQL with explicit model consent.",
    )))
}

async fn handle(
    State(state): State<Arc<Dash>>,
    input: Result<Json<Request>, JsonRejection>,
) -> HttpResponse {
    let Ok(Json(request)) = input else {
        return error(AppError::usage(
            "Invalid analytical interpretation request.",
        ));
    };
    match run(&state, request).await {
        Ok(response) => Json(response).into_response(),
        Err(failure) => error(failure),
    }
}

fn error(failure: AppError) -> HttpResponse {
    (StatusCode::BAD_REQUEST, Json(failure)).into_response()
}

async fn run(state: &Dash, request: Request) -> Result<Response, AppError> {
    request.validate()?;
    let _permit = permit(state)?;
    let configuration = configuration(state).await?;
    if configuration
        .assistant
        .as_ref()
        .is_some_and(|assistant| !assistant.enabled)
    {
        return Err(AppError::configuration(
            "Enable Mashy in this dashboard before interpreting history.",
        ));
    }
    let shared = configuration
        .shared
        .as_ref()
        .ok_or_else(|| AppError::configuration("Set up the Mash service first."))?;
    analytics::interpret(shared, &request).await
}

/// One of the questions Mashy answers at once, or the reason there is none.
pub(super) fn permit(state: &Dash) -> Result<tokio::sync::SemaphorePermit<'_>, AppError> {
    state.questions.try_acquire().map_err(|_| {
        AppError::configuration("The model is busy. Wait for the current question to finish.")
    })
}

/// The configuration with Mashy's model, as the Mash service offers it, and
/// this machine's credential for the service's gateway, when Mashy is on.
/// The model's key is the service's alone.
pub(crate) async fn assistant(
    state: &Dash,
) -> Result<(config::ResolvedConfig, config::Assistant, String), AppError> {
    let configuration = configuration(state).await?;
    let assistant = mash_app::core::assistant::through_service(&configuration)
        .await?
        .filter(|assistant| assistant.enabled)
        .ok_or_else(|| {
            AppError::configuration(
                "Enable Mashy, and give the Mash service an [assistant] table naming your model service and this group.",
            )
        })?;
    let token = assistant.token().ok_or_else(|| {
        AppError::configuration("Set this machine's Mash service credential first.")
    })?;
    Ok((configuration, assistant, token))
}

async fn configuration(state: &Dash) -> Result<config::ResolvedConfig, AppError> {
    let path = state.paths.config.clone();
    tokio::task::spawn_blocking(move || config::load(path.as_deref()))
        .await
        .map_err(|_| AppError::internal("load analytical assistant configuration"))?
}

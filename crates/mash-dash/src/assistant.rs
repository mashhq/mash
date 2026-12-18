//! Dashboard feature status and same-origin relay for the Mash service's
//! chat. The browser owns its conversation and receives server events as
//! they arrive; dropping its response also drops the service stream.
use super::Dash;
use crate::{AppError, config::Assistant};
use axum::{
    extract::State,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use mash_app::shared::{
    client,
    protocol::assistant::{Ask, Event, Question},
};
use std::{sync::Arc, time::Duration};

pub(super) const MAX_QUESTIONS: usize = 2;
pub(super) use mash_app::model::CLIENT;

/// Whether this dashboard has an assistant.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub(super) struct Status {
    enabled: bool,
    /// The configured model's name, when the assistant is on.
    model: Option<String>,
}

/// How long the service may take to list its models.
const LISTING_DEADLINE: Duration = Duration::from_secs(10);
/// Bytes of a model listing that are read.
const MAX_LISTING: usize = 8 * 1024 * 1024;
/// Models offered as choices.
const MAX_MODELS: usize = 5_000;

/// The models the configured service offers, by the names it knows them by.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub(super) struct Models {
    models: Vec<String>,
}

#[derive(serde::Deserialize)]
struct Listing {
    data: Vec<Listed>,
}
#[derive(serde::Deserialize)]
struct Listed {
    id: String,
}

/// The names in a service's listing that could be configured, in order.
fn listed(body: &[u8]) -> Option<Vec<String>> {
    let listing: Listing = serde_json::from_slice(body).ok()?;
    let mut models: Vec<String> = listing
        .data
        .into_iter()
        .map(|model| model.id)
        .filter(|id| !id.trim().is_empty() && id.len() <= 200)
        .collect();
    models.sort_unstable();
    models.dedup();
    models.truncate(MAX_MODELS);
    Some(models)
}

/// Asks the service for its models, once. The switch does not matter here:
/// a model can be chosen while the assistant is off.
async fn models(State(state): State<Arc<Dash>>) -> Response {
    let Some((assistant, token)) = service(&state).await else {
        return refusal(StatusCode::NOT_FOUND, "no assistant is configured");
    };
    let unreachable = || {
        refusal(
            StatusCode::BAD_GATEWAY,
            "the model service did not list its models",
        )
    };
    let Ok(client) = CLIENT.as_ref() else {
        return unreachable();
    };
    let url = assistant.models_endpoint();
    let request = client.get(&url).bearer_auth(token);
    let sent = mash_app::model::gateway::stamp(request, &url)
        .timeout(LISTING_DEADLINE)
        .send()
        .await;
    let Ok(mut response) = sent else {
        return unreachable();
    };
    if !response.status().is_success() {
        return unreachable();
    }
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        if body.len() + chunk.len() > MAX_LISTING {
            return unreachable();
        }
        body.extend_from_slice(&chunk);
    }
    match listed(&body) {
        Some(models) => axum::Json(Models { models }).into_response(),
        None => unreachable(),
    }
}

/// The assistant when it is configured, switched on and has its key.
async fn configured(state: &Dash) -> Option<(Assistant, String)> {
    service(state)
        .await
        .filter(|(assistant, ..)| assistant.enabled)
}

/// The model the service offers and this machine's credential for its gateway.
async fn service(state: &Dash) -> Option<(Assistant, String)> {
    let path = state.paths.config.clone();
    let config = tokio::task::spawn_blocking(move || crate::config::load(path.as_deref()))
        .await
        .ok()?
        .ok()?;
    let assistant = mash_app::core::assistant::through_service(&config)
        .await
        .ok()??;
    let token = assistant.token()?;
    Some((assistant, token))
}

pub(super) fn routes(router: aide::axum::ApiRouter<Arc<Dash>>) -> aide::axum::ApiRouter<Arc<Dash>> {
    use super::contract::{changes, reads};
    router
        .api_route(
            "/api/assistant/models",
            aide::axum::routing::get_with(
                models,
                reads::<Models>(
                    "/api/assistant/models",
                    "The models the configured service offers.",
                ),
            ),
        )
        .api_route(
            "/api/assistant",
            aide::axum::routing::get_with(
                status,
                reads::<Status>("/api/assistant", "Whether this dashboard has an assistant."),
            )
            .post_with(
                ask,
                changes::<Event>(
                    "/api/assistant",
                    "Ask the assistant; the answer is a text/event-stream of these events.",
                ),
            ),
        )
}

async fn status(State(state): State<Arc<Dash>>) -> Response {
    let model = configured(&state)
        .await
        .map(|(assistant, ..)| assistant.model);
    axum::Json(Status {
        enabled: model.is_some(),
        model,
    })
    .into_response()
}

fn refusal(status: StatusCode, message: &str) -> Response {
    (status, axum::Json(AppError::configuration(message))).into_response()
}

/// Send one bounded request. The service runs and accounts for the model;
/// this connection only relays its authenticated event stream.
async fn ask(
    State(state): State<Arc<Dash>>,
    input: Result<axum::Json<Ask>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Ok(axum::Json(ask)) = input else {
        return refusal(StatusCode::BAD_REQUEST, "invalid question");
    };
    if let Err(error) = ask.validate() {
        return refusal(StatusCode::BAD_REQUEST, &error.error.message);
    }
    let Ok(permit) = state.questions.clone().try_acquire_owned() else {
        return refusal(
            StatusCode::TOO_MANY_REQUESTS,
            "Mashy is answering other questions; try again in a moment",
        );
    };
    let path = state.paths.config.clone();
    let local = tokio::task::spawn_blocking(move || {
        let config = crate::config::load(path.as_deref()).ok()?;
        if config
            .assistant
            .as_ref()
            .is_some_and(|assistant| !assistant.enabled)
        {
            return None;
        }
        let server = config.shared.clone()?;
        let local = mash_app::core::assistant::local_status(&config);
        Some((server, local))
    })
    .await;
    let Ok(Some((server, local))) = local else {
        return unavailable();
    };
    let Ok(response) = client::assistant::ask(&server, &Question { ask, local }).await else {
        return refusal(
            StatusCode::BAD_GATEWAY,
            "could not reach the Mash assistant",
        );
    };
    match response.status() {
        StatusCode::OK
            if response
                .headers()
                .get(header::CONTENT_TYPE)
                .is_some_and(|header| header.as_bytes().starts_with(b"text/event-stream")) =>
        {
            ()
        }
        StatusCode::CONFLICT => return unavailable(),
        StatusCode::TOO_MANY_REQUESTS => {
            return refusal(
                StatusCode::TOO_MANY_REQUESTS,
                "Mashy is answering other questions; try again in a moment",
            );
        }
        StatusCode::NOT_FOUND => {
            return refusal(
                StatusCode::BAD_GATEWAY,
                "this Mash service does not yet support assistant questions; update the service",
            );
        }
        StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE => {
            return refusal(
                StatusCode::BAD_REQUEST,
                "the Mash assistant rejected the question",
            );
        }
        _ => {
            return refusal(
                StatusCode::BAD_GATEWAY,
                "the Mash assistant did not return an answer",
            );
        }
    }
    let relayed = async_stream::stream! {
        let _permit = permit;
        let mut bytes = response.bytes_stream();
        while let Some(chunk) = futures_util::StreamExt::next(&mut bytes).await {
            yield chunk;
        }
    };
    (
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        axum::body::Body::from_stream(relayed),
    )
        .into_response()
}

fn unavailable() -> Response {
    refusal(
        StatusCode::CONFLICT,
        "no assistant is configured; the Mash service's configuration needs an [assistant] table naming the model service and this group",
    )
}

// Reflection uses these types until its section writer moves to the service.
pub(crate) use mash_app::model::{Call, Completion, Definition, Function, Message, Tool};

#[cfg(test)]
mod tests;

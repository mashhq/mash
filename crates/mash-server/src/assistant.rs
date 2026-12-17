//! The model gateway: every language-model request of the dashboard's
//! (Mashy, report sections and Your month, interpretations, question steps)
//! comes here with a machine's credential, and the service sends it on to
//! the model service its `[assistant]` names, with the key only the service
//! holds. The gateway speaks that service's own `OpenAI`-compatible dialect,
//! so the dashboard keeps its orchestration (lookups, caps, one correction)
//! and the service enforces what every request may be: a model it names,
//! the read-only lookups in the protocol's fixed list, a bounded body and
//! reply, the configured reasoning effort, and the group's monthly limits,
//! checked before anything is sent. A request is sent once and never
//! retried; at most four are in flight. What each spent is recorded without
//! its text. A group the configuration does not name gets nothing.
use crate::{ApiError, App, AppError, Identity};
use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mash_protocol::shared::protocol::assistant::{AssistantSpend, AssistantStatus, Dialect};
use mash_protocol::shared::server::configuration::{Assistant, GroupAssistant};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod forward;
mod request;
mod spend;
#[cfg(test)]
mod tests;
pub(crate) use forward::completions;

/// Requests forwarded at once, across every group.
const IN_FLIGHT: usize = 4;
/// Bytes of a model listing that are passed on.
const MAX_LISTING: usize = 8 * 1024 * 1024;
const LISTING_DEADLINE: Duration = Duration::from_secs(10);

/// The configured model service, its key, and what requests in flight hold.
#[derive(Clone)]
pub(crate) struct Gateway {
    config: Option<Arc<Assistant>>,
    token: Option<Arc<str>>,
    /// Why the gateway sends nothing although configured.
    unavailable: Option<String>,
    in_flight: Arc<tokio::sync::Semaphore>,
    /// Tokens held back by each group's requests in flight.
    reserved: Arc<Mutex<HashMap<String, u64>>>,
}

impl Default for Gateway {
    fn default() -> Self {
        Self::configured(None)
    }
}

/// What a request is sent with.
#[derive(Clone)]
pub(crate) struct Service {
    pub(crate) config: Arc<Assistant>,
    pub(crate) token: Arc<str>,
    pub(crate) limits: GroupAssistant,
}

impl Gateway {
    /// From the server's configuration, with the key read from the
    /// environment variable it names.
    pub(crate) fn configured(config: Option<Assistant>) -> Self {
        let (token, unavailable) = match config.as_ref().map(Assistant::token) {
            Some(Ok(token)) => (Some(Arc::from(token)), None),
            Some(Err(error)) => (None, Some(error.error.message)),
            None => (None, None),
        };
        Self {
            config: config.map(Arc::new),
            token,
            unavailable,
            in_flight: Arc::new(tokio::sync::Semaphore::new(IN_FLIGHT)),
            reserved: Arc::default(),
        }
    }

    /// With a given key, as tests make it.
    #[cfg(test)]
    pub(crate) fn with_token(config: Assistant, token: &str) -> Self {
        Self {
            token: Some(Arc::from(token)),
            unavailable: None,
            ..Self::configured(Some(config))
        }
    }

    /// The configuration, when it names `group`.
    fn group(&self, group: &str) -> Option<(Arc<Assistant>, GroupAssistant)> {
        let config = self.config.clone()?;
        let limits = config.group(group)?.clone();
        Some((config, limits))
    }

    /// What `group`'s requests are sent with, or why there is nothing.
    pub(crate) fn service(&self, group: &str) -> Result<Service, AppError> {
        let (config, limits) = self.group(group).ok_or_else(not_set_up)?;
        let token = self.token.clone().ok_or_else(|| {
            AppError::configuration(
                self.unavailable
                    .clone()
                    .unwrap_or_else(|| "the assistant service's key is not set".to_owned()),
            )
        })?;
        Ok(Service {
            config,
            token,
            limits,
        })
    }
}

fn not_set_up() -> AppError {
    AppError::configuration(
        "The assistant is not set up for this group: the service's configuration needs an [assistant] table that names the model service and this group.",
    )
}

/// The dialect a gateway route names.
#[derive(serde::Deserialize, schemars::JsonSchema)]
pub(crate) struct Route {
    /// `openai` or `openrouter`: the configured model service's.
    dialect: String,
}

/// The dialect a route names, when it is the configured service's.
fn dialect(service: &Service, route: &Route) -> Result<Dialect, AppError> {
    let dialect = service.config.dialect();
    if Dialect::parse(&route.dialect) == Some(dialect) {
        Ok(dialect)
    } else {
        Err(AppError::usage(format!(
            "the assistant's model service speaks the {} dialect; send requests to /v1/assistant/{}",
            dialect.as_str(),
            dialect.as_str()
        )))
    }
}

/// Whether the service makes model requests for the caller's group, with
/// which models, and what the group spent this month.
pub(crate) async fn status(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
) -> Result<Json<AssistantStatus>, ApiError> {
    let Some((config, limits)) = app.assistant.group(&identity.group_id) else {
        return Ok(Json(AssistantStatus {
            enabled: false,
            model: None,
            reflection_model: None,
            reflection_max_tokens: None,
            reasoning_effort: None,
            dialect: None,
            unavailable: Some(not_set_up().error.message),
            month: None,
        }));
    };
    let spent = app.store.history().model_spend(&identity.group_id).await?;
    Ok(Json(AssistantStatus {
        enabled: app.assistant.token.is_some(),
        model: Some(config.model.clone()),
        reflection_model: Some(config.reflection_model().to_owned()),
        reflection_max_tokens: Some(config.reflection_max_tokens),
        reasoning_effort: config.reasoning_effort,
        dialect: Some(config.dialect()),
        unavailable: app.assistant.unavailable.clone(),
        month: Some(AssistantSpend {
            input_tokens: spent.totals.input_tokens,
            cached_input_tokens: Some(spent.cached_input_tokens),
            output_tokens: spent.totals.output_tokens,
            cost_usd: spent.totals.cost_usd,
            cost_estimated: spent.totals.cost_estimated,
            token_limit: limits.monthly_token_limit,
            cost_limit_usd: limits.monthly_cost_limit_usd,
        }),
    }))
}

/// The model service's own listing, passed on: the dashboard offers its
/// models as choices and reads their prices from it.
pub(crate) async fn models(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    Path(route): Path<Route>,
) -> Result<Response, ApiError> {
    let service = app.assistant.service(&identity.group_id)?;
    dialect(&service, &route)?;
    let client = mash_llm::CLIENT
        .as_ref()
        .map_err(|_| AppError::internal("the model client is unavailable"))?;
    let url = format!("{}/models", service.config.base_url.trim_end_matches('/'));
    let response = client
        .get(url)
        .bearer_auth(&*service.token)
        .timeout(LISTING_DEADLINE)
        .send()
        .await
        .map_err(|_| unanswered())?;
    let status = response.status();
    let kind = forward::content_type(&response);
    let body = forward::bounded(response, MAX_LISTING)
        .await
        .ok_or_else(unanswered)?;
    tracing::info!(group = %identity.group_id, status = status.as_u16(), bytes = body.len(), "assistant models listed");
    Ok((status, [(axum::http::header::CONTENT_TYPE, kind)], body).into_response())
}

/// The model service did not answer, or not within its bounds.
fn unanswered() -> ApiError {
    ApiError(
        StatusCode::BAD_GATEWAY,
        AppError::shared("the assistant's model service did not answer; nothing was retried"),
    )
}

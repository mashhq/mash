//! Annotation, service work the person asks for: an estimate of what a run
//! over a selection would send and cost, a run started only against that
//! estimate, its progress and its cancellation, and a chat's annotation read
//! back, and the person's correction of it. The service's `[annotation]` configuration names the model service
//! and the groups that opted in; nothing is annotated for another group, and
//! nothing runs unless a run was started. One run at a time in a group.
use crate::{ApiError, App, AppError, Identity, json};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_protocol::shared::protocol::annotations::{
    Calibration, Cancel, ChatAnnotation, ChatRequest, Correct, Corrected, Estimate, MonthSpend,
    Run, RunRequest, RunStatus, Selection,
};
use mash_protocol::shared::server::configuration::{Annotation, GroupAnnotation};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub(crate) mod background;
pub(crate) mod plan;
pub(crate) mod run;
mod starting;
#[cfg(test)]
mod tests;
pub(crate) mod writer;
use mash_llm::pricing::{self, Pricing};

/// The annotation service, its key, and the runs in progress by group.
#[derive(Clone, Default)]
pub(crate) struct Annotations {
    config: Option<Arc<Annotation>>,
    token: Option<Arc<str>>,
    /// Why annotation is unavailable although configured.
    unavailable: Option<String>,
    running: Arc<Mutex<HashMap<String, Active>>>,
    /// Wakes background work after a decision of the person's.
    wake: Arc<tokio::sync::Notify>,
}

/// A run in progress.
#[derive(Clone)]
pub(crate) struct Active {
    pub(crate) id: String,
    pub(crate) run: Arc<Mutex<Run>>,
    pub(crate) cancel: Arc<AtomicBool>,
    /// Background work's, which a run the person starts goes before.
    pub(crate) background: bool,
}

/// What a run sends with.
#[derive(Clone)]
pub(crate) struct Service {
    pub(crate) config: Arc<Annotation>,
    pub(crate) token: Arc<str>,
    pub(crate) pricing: Option<Pricing>,
    /// Whether the model takes a `reasoning` parameter, where the service's
    /// listing says; one listed without it is sent none.
    pub(crate) reasons: Option<bool>,
}

impl Service {
    /// The service with its listed prices, read within the hour.
    pub(crate) async fn priced(mut self) -> Self {
        let config = &self.config;
        let listed = pricing::model_listed(&config.base_url, &self.token, &config.model).await;
        self.pricing = listed.pricing;
        self.reasons = listed.reasoning;
        self
    }

    /// Reasoning tokens an estimate counts on per request: none for a model
    /// listed as taking none, or with reasoning off.
    pub(crate) fn expected_reasoning(&self) -> u32 {
        if self.reasons == Some(false) {
            0
        } else {
            self.config.expected_reasoning()
        }
    }

    /// Tokens each request's reply allowance holds for reasoning, which is
    /// what a request can cost beyond its reply's room: none for a model
    /// listed as taking none.
    pub(crate) fn reasoning_headroom(&self) -> u32 {
        if self.reasons == Some(false) {
            0
        } else {
            self.config.reasoning_headroom()
        }
    }

    /// What requests ask of the model's reasoning: the configured effort or
    /// budget, or nothing for a model listed as taking no reasoning, which
    /// a service holding requests to every parameter would refuse.
    pub(crate) fn reasoning(&self) -> mash_search::config::Reasoning {
        if self.reasons == Some(false) {
            mash_search::config::Reasoning::default()
        } else {
            self.config.reasoning()
        }
    }
}

impl Annotations {
    /// From the server's configuration, with the key read from the
    /// environment variable it names.
    pub(crate) fn configured(config: Option<Annotation>) -> Self {
        let Some(config) = config else {
            return Self::default();
        };
        let (token, unavailable) = match config.token() {
            Ok(token) => (Some(Arc::from(token)), None),
            Err(error) => (None, Some(error.error.message)),
        };
        Self {
            config: Some(Arc::new(config)),
            token,
            unavailable,
            ..Self::default()
        }
    }

    /// With a given key, as tests make it.
    #[cfg(feature = "test-support")]
    pub(crate) fn with_token(config: Annotation, token: &str) -> Self {
        Self {
            config: Some(Arc::new(config)),
            token: Some(Arc::from(token)),
            ..Self::default()
        }
    }

    fn service(&self, group: &str) -> Result<(Service, GroupAnnotation), AppError> {
        let not_set_up = || {
            AppError::configuration(
                "Annotation is not set up for this group: the service's configuration needs an [annotation] table that names the model service and this group.",
            )
        };
        let config = self.config.clone().ok_or_else(not_set_up)?;
        let limits = config.group(group).cloned().ok_or_else(not_set_up)?;
        let token = self.token.clone().ok_or_else(|| {
            AppError::configuration(
                self.unavailable
                    .clone()
                    .unwrap_or_else(|| "the annotation service's key is not set".to_owned()),
            )
        })?;
        Ok((
            Service {
                config,
                token,
                pricing: None,
                reasons: None,
            },
            limits,
        ))
    }

    /// The model that annotates for a group, when it may.
    pub(crate) fn model(&self, group: &str) -> Option<&str> {
        let config = self.config.as_deref()?;
        config.group(group)?;
        Some(config.model.as_str())
    }

    fn active(&self, group: &str) -> Option<Active> {
        self.running.lock().ok()?.get(group).cloned()
    }
}

/// A run's group is free again.
pub(crate) fn finished(app: &App, group: &str) {
    if let Ok(mut running) = app.annotations.running.lock() {
        running.remove(group);
    }
}

pub(super) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::post;
    aide::axum::ApiRouter::new()
        .api_route("/v1/annotations/estimate", post(estimate))
        .api_route("/v1/annotations/runs", post(starting::start))
        .api_route("/v1/annotations/runs/status", post(status))
        .api_route("/v1/annotations/runs/cancel", post(cancel))
        .api_route("/v1/annotations/chat", post(chat))
        .api_route("/v1/annotations/correct", post(correct))
        .api_route("/v1/annotations/summarize", post(starting::summarize))
        .merge(background::routes())
}

async fn estimate(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Selection>, JsonRejection>,
) -> Result<Json<Estimate>, ApiError> {
    let selection = json(input)?;
    let (service, limits) = app.annotations.service(&identity.group_id)?;
    let service = service.priced().await;
    let planned = plan::plan(&app, &identity, &service, &limits, &selection, true).await?;
    Ok(Json(planned.estimate))
}

async fn status(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<RunRequest>, JsonRejection>,
) -> Result<Json<RunStatus>, ApiError> {
    json(input)?;
    Ok(Json(status_of(&app, &identity.group_id).await?))
}

/// Whether the group may annotate, its run, and this month's spend.
async fn status_of(app: &App, group: &str) -> Result<RunStatus, AppError> {
    let service = app.annotations.service(group).ok();
    let month = match &service {
        Some((_, limits)) => {
            let spent = app.store.history().annotation_spend(group).await?;
            Some(MonthSpend {
                input_tokens: spent.input_tokens,
                output_tokens: spent.output_tokens,
                cost_usd: spent.cost_usd,
                cost_estimated: spent.cost_estimated,
                limit: limits.monthly_token_limit,
            })
        }
        None => None,
    };
    let calibration = match &service {
        Some((service, _)) => app
            .store
            .history()
            .output_per_request(group, &service.config.model)
            .await?
            .map(|output_per_request| Calibration {
                model: service.config.model.clone(),
                output_per_request,
            }),
        None => None,
    };
    Ok(RunStatus {
        enabled: service.is_some(),
        run: current(app, group, false).await?,
        month,
        estimate_margin_percent: service
            .as_ref()
            .map(|(_, limits)| limits.estimate_margin_percent),
        calibration,
    })
}

/// The group's run in progress or latest, of those the person or their
/// agent asked for (`background` false) or of background work.
async fn current(app: &App, group: &str, background: bool) -> Result<Option<Run>, AppError> {
    if let Some(active) = app.annotations.active(group)
        && active.background == background
    {
        return Ok(active.run.lock().ok().map(|run| run.clone()));
    }
    app.store
        .history()
        .latest_annotation_run(group, None, background)
        .await
}

async fn cancel(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Cancel>, JsonRejection>,
) -> Result<Json<RunStatus>, ApiError> {
    let input = json(input)?;
    if let Some(active) = app.annotations.active(&identity.group_id)
        && active.id == input.id
    {
        active.cancel.store(true, Ordering::SeqCst);
    }
    Ok(Json(status_of(&app, &identity.group_id).await?))
}

async fn chat(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<ChatRequest>, JsonRejection>,
) -> Result<Json<ChatAnnotation>, ApiError> {
    let input = json(input)?;
    if input.chat_id.is_empty() || input.chat_id.len() > 4096 {
        return Err(AppError::usage("invalid chat annotation request").into());
    }
    Ok(Json(app.store.chat_annotation(&identity, &input).await?))
}

/// The person's correction of a chat's annotation, as the page read it. It
/// calls no model, and works whether or not the group may annotate now.
async fn correct(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Correct>, JsonRejection>,
) -> Result<Json<Corrected>, ApiError> {
    let input = json(input)?;
    Ok(Json(app.store.correct_annotation(&identity, &input).await?))
}

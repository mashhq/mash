//! Annotation, service work the person asks for: an estimate of what a run
//! over a selection would send and cost, a run started only against that
//! estimate, its progress and its cancellation, and a chat's annotation read
//! back, and the person's correction of it. The service's `[annotation]` configuration names the model service
//! and the groups that opted in; nothing is annotated for another group, and
//! nothing runs unless a run was started. One run at a time in a group.
use crate::{ApiError, App, AppError, Identity, json};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_app::shared::protocol::annotations::{
    Annotator, Cancel, ChatAnnotation, ChatRequest, Correct, Corrected, Estimate, MonthSpend, Run,
    RunRequest, RunState, RunStatus, Selection, Start,
};
use mash_app::shared::server::configuration::{Annotation, GroupAnnotation};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod plan;
mod pricing;
mod run;
#[cfg(test)]
mod tests;
pub(crate) mod writer;
use pricing::Pricing;

/// How long a service's price listing is trusted.
const PRICES_KEPT: Duration = Duration::from_secs(3600);

/// The annotation service, its key, and the runs in progress by group.
#[derive(Clone, Default)]
pub(crate) struct Annotations {
    config: Option<Arc<Annotation>>,
    token: Option<Arc<str>>,
    /// Why annotation is unavailable although configured.
    unavailable: Option<String>,
    running: Arc<Mutex<HashMap<String, Active>>>,
    prices: Arc<Mutex<Option<Prices>>>,
}

/// A price listing as last read, and when.
type Prices = (Instant, Option<Pricing>);

/// A run in progress.
#[derive(Clone)]
pub(crate) struct Active {
    pub(crate) id: String,
    pub(crate) run: Arc<Mutex<Run>>,
    pub(crate) cancel: Arc<AtomicBool>,
}

/// What a run sends with.
#[derive(Clone)]
pub(crate) struct Service {
    pub(crate) config: Arc<Annotation>,
    pub(crate) token: Arc<str>,
    pub(crate) pricing: Option<Pricing>,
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
    #[cfg(test)]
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
            },
            limits,
        ))
    }

    async fn priced(&self, mut service: Service) -> Service {
        let cached = self.prices.lock().ok().and_then(|prices| {
            prices
                .as_ref()
                .filter(|(at, _)| at.elapsed() < PRICES_KEPT)
                .map(|(_, price)| *price)
        });
        if let Some(price) = cached {
            service.pricing = price;
            return service;
        }
        let price = pricing::fetch(&service.config, &service.token).await;
        if let Ok(mut prices) = self.prices.lock() {
            *prices = Some((Instant::now(), price));
        }
        service.pricing = price;
        service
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
        .api_route("/v1/annotations/runs", post(start))
        .api_route("/v1/annotations/runs/status", post(status))
        .api_route("/v1/annotations/runs/cancel", post(cancel))
        .api_route("/v1/annotations/chat", post(chat))
        .api_route("/v1/annotations/correct", post(correct))
}

async fn estimate(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Selection>, JsonRejection>,
) -> Result<Json<Estimate>, ApiError> {
    let selection = json(input)?;
    let (service, limits) = app.annotations.service(&identity.group_id)?;
    let service = app.annotations.priced(service).await;
    let planned = plan::plan(
        &app,
        &identity,
        &service.config,
        &limits,
        &selection,
        service.pricing,
    )
    .await?;
    Ok(Json(planned.estimate))
}

async fn start(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Start>, JsonRejection>,
) -> Result<Json<RunStatus>, ApiError> {
    let input = json(input)?;
    let (service, limits) = app.annotations.service(&identity.group_id)?;
    if app.annotations.active(&identity.group_id).is_some() {
        return Err(AppError::conflict("A run is already annotating this group's chats.").into());
    }
    let service = app.annotations.priced(service).await;
    let planned = plan::plan(
        &app,
        &identity,
        &service.config,
        &limits,
        &input.selection,
        service.pricing,
    )
    .await?;
    allowed(&planned.estimate, &input.token)?;
    let run = new_run(&identity, &service, &planned);
    let active = Active {
        id: run.id.clone(),
        run: Arc::new(Mutex::new(run.clone())),
        cancel: Arc::new(AtomicBool::new(false)),
    };
    {
        let mut running = app
            .annotations
            .running
            .lock()
            .map_err(|_| AppError::internal("annotation runs lock"))?;
        if running.contains_key(&identity.group_id) {
            return Err(
                AppError::conflict("A run is already annotating this group's chats.").into(),
            );
        }
        running.insert(identity.group_id.clone(), active.clone());
    }
    let scope = serde_json::to_value(&input.selection)
        .map_err(|_| AppError::internal("encode annotation selection"))?;
    let recorded = app
        .store
        .history()
        .start_annotation_run(mash_app::annotation_history::RunRow {
            group_id: &identity.group_id,
            node_id: &identity.node_id,
            requested_by: input.requested_by,
            run: &run,
            prompt_digest: &writer::prompt_digest(),
            scope,
        })
        .await;
    if let Err(error) = recorded {
        finished(&app, &identity.group_id);
        return Err(error.into());
    }
    tokio::spawn(run::run(app.clone(), identity, service, planned, active));
    Ok(Json(RunStatus {
        enabled: true,
        run: Some(run),
        month: None,
    }))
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
                limit: limits.monthly_token_limit,
            })
        }
        None => None,
    };
    Ok(RunStatus {
        enabled: service.is_some(),
        run: current(app, group).await?,
        month,
    })
}

async fn current(app: &App, group: &str) -> Result<Option<Run>, AppError> {
    if let Some(active) = app.annotations.active(group) {
        return Ok(active.run.lock().ok().map(|run| run.clone()));
    }
    app.store.history().latest_annotation_run(group, None).await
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

/// Refuse a start whose estimate changed or that passes a limit.
fn allowed(estimate: &Estimate, token: &str) -> Result<(), AppError> {
    if estimate.token != token {
        return Err(AppError::conflict(
            "The selection changed since its estimate. Estimate again before starting.",
        ));
    }
    if estimate.to_annotate > estimate.run_limit {
        return Err(AppError::usage(format!(
            "This run would send {} chats; one run sends at most {} for this group. Choose a shorter period or fewer projects.",
            estimate.to_annotate, estimate.run_limit
        )));
    }
    if let Some(limit) = estimate.month_limit
        && estimate.month_used + estimate.input_tokens + estimate.output_tokens > limit
    {
        return Err(AppError::usage(
            "This run would pass the group's monthly token limit. Choose fewer chats.",
        ));
    }
    Ok(())
}

/// A run as it starts.
fn new_run(identity: &Identity, service: &Service, planned: &plan::Planned) -> Run {
    let estimate = &planned.estimate;
    let started = jiff::Timestamp::now().as_millisecond();
    let id = blake3::hash(
        format!(
            "{}\0{}\0{started}\0{}",
            identity.group_id, identity.node_id, estimate.token
        )
        .as_bytes(),
    )
    .to_hex()[..32]
        .to_owned();
    Run {
        id,
        state: RunState::Running,
        annotator: Annotator::ChatFacets,
        annotator_version: writer::VERSION,
        model: service.config.model.clone(),
        service: service.config.host(),
        started_at: started,
        finished_at: None,
        planned: estimate.to_annotate + u64::try_from(planned.exclude.len()).unwrap_or(0),
        done: 0,
        failed: 0,
        excluded: 0,
        estimated_input_tokens: estimate.input_tokens,
        estimated_output_tokens: estimate.output_tokens,
        estimated_cost_usd: estimate.cost_usd,
        input_tokens: 0,
        output_tokens: 0,
        cost_usd: None,
        message: None,
    }
}

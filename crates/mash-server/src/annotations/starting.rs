//! Starting a run: against the estimate the person confirmed, or, for
//! Summarize, for one chat without an estimate of its own (the person
//! pressed it for that chat), within the group's limits all the same.
use super::{Active, Service, finished, plan, run, writer};
use crate::{ApiError, App, AppError, Identity, json};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_app::shared::protocol::annotations::{
    Annotator, ChatRef, ChatRequest, Estimate, Requester, Run, RunState, RunStatus, Selection,
    Start,
};
use mash_app::shared::protocol::chapters::{Chapters, ChatChapters};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub(super) async fn start(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Start>, JsonRejection>,
) -> Result<Json<RunStatus>, ApiError> {
    let input = json(input)?;
    let (service, planned) = planned(&app, &identity, &input.selection, true).await?;
    allowed(&planned.estimate, &input.token)?;
    let (run, active) = begin(&app, &identity, &service, &planned, &input).await?;
    let budget = budget(&service, &identity, &planned);
    tokio::spawn(run::run(
        app.clone(),
        identity,
        service,
        planned,
        active,
        budget,
    ));
    Ok(Json(RunStatus {
        enabled: true,
        run: Some(run),
        month: None,
        estimate_margin_percent: None,
        calibration: None,
    }))
}

/// The service and the plan for a selection, when the group may annotate
/// and no run is annotating its chats.
async fn planned(
    app: &App,
    identity: &Identity,
    selection: &Selection,
    rebuild_topics: bool,
) -> Result<(Service, plan::Planned), AppError> {
    let (service, limits) = app.annotations.service(&identity.group_id)?;
    if let Some(active) = app.annotations.active(&identity.group_id) {
        if active.background {
            // The person's run goes first: background work stops admitting
            // chats, and those in flight finish their requests.
            active
                .cancel
                .store(true, std::sync::atomic::Ordering::SeqCst);
            return Err(AppError::conflict(
                "Background annotation is finishing the chats it is sending. Start again in a moment.",
            ));
        }
        return Err(AppError::conflict(
            "A run is already annotating this group's chats.",
        ));
    }
    let service = service.priced().await;
    let planned = plan::plan(
        app,
        identity,
        &service.config,
        &limits,
        selection,
        service.pricing,
        rebuild_topics,
    )
    .await?;
    Ok((service, planned))
}

/// What a run the person or their agent asked for may spend: the group's
/// monthly limit.
fn budget(service: &Service, identity: &Identity, planned: &plan::Planned) -> run::Budget {
    let group = service.config.group(&identity.group_id);
    let estimate = &planned.estimate;
    run::Budget::monthly(
        group.and_then(|group| group.monthly_token_limit),
        estimate.month_used,
        run::Approved::of(
            estimate.input_tokens + estimate.output_tokens,
            estimate.cost_usd,
            group.map_or(mash_app::model::spend::DEFAULT_MARGIN_PERCENT, |group| {
                group.estimate_margin_percent
            }),
        ),
    )
}

/// Record a run as started and hold the group's place for it.
pub(super) async fn begin(
    app: &App,
    identity: &Identity,
    service: &Service,
    planned: &plan::Planned,
    input: &Start,
) -> Result<(Run, Active), AppError> {
    let run = new_run(identity, service, planned, input.requested_by);
    let active = Active {
        id: run.id.clone(),
        run: Arc::new(Mutex::new(run.clone())),
        cancel: Arc::new(AtomicBool::new(false)),
        background: run.background,
    };
    {
        let mut running = app
            .annotations
            .running
            .lock()
            .map_err(|_| AppError::internal("annotation runs lock"))?;
        if running.contains_key(&identity.group_id) {
            return Err(AppError::conflict(
                "A run is already annotating this group's chats.",
            ));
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
        finished(app, &identity.group_id);
        return Err(error);
    }
    Ok((run, active))
}

/// Summarize one chat: what pressing Summarize asks when the service
/// annotates for the group. Its chapter notes, annotation, summary and
/// titles are written as one run of that chat, within the group's limits,
/// and the chapters answered as they then are.
pub(super) async fn summarize(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<ChatRequest>, JsonRejection>,
) -> Result<Json<ChatChapters>, ApiError> {
    let input = json(input)?;
    if input.chat_id.is_empty() || input.chat_id.len() > 4096 {
        return Err(AppError::usage("name the chat to summarize").into());
    }
    let selection = Selection {
        chats: Some(vec![ChatRef {
            node_id: input.node_id.clone(),
            chat_id: input.chat_id.clone(),
        }]),
        ..Selection::default()
    };
    // Summarize places the chat's topic phrases but never builds topics
    // again: the page waits for it.
    let (service, planned) = planned(&app, &identity, &selection, false).await?;
    allowed(&planned.estimate, &planned.estimate.token)?;
    let start = Start {
        selection,
        token: planned.estimate.token.clone(),
        requested_by: Requester::Person,
    };
    let (_, active) = begin(&app, &identity, &service, &planned, &start).await?;
    let budget = budget(&service, &identity, &planned);
    // The page waits for it; the work finishes and is kept even if it goes.
    let work = tokio::spawn(run::run(
        app.clone(),
        identity.clone(),
        service,
        planned,
        active.clone(),
        budget,
    ));
    let _ = work.await;
    let ended = active.run.lock().ok().map(|run| run.clone());
    if let Some(run) = ended
        && run.done == 0
        && let Some(message) = run.message.or_else(|| {
            (run.failed > 0)
                .then(|| "The chat could not be summarized; its notes say why.".to_owned())
        })
    {
        return Err(AppError::configuration(message).into());
    }
    Ok(Json(
        app.store
            .chapters(
                &identity,
                Chapters {
                    node_id: input.node_id,
                    chat_id: input.chat_id,
                },
            )
            .await?,
    ))
}

/// Refuse a start whose estimate changed or that passes a limit.
pub(super) fn allowed(estimate: &Estimate, token: &str) -> Result<(), AppError> {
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
fn new_run(
    identity: &Identity,
    service: &Service,
    planned: &plan::Planned,
    requested_by: Requester,
) -> Run {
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
        chapters_planned: estimate.chapters,
        chapters_done: 0,
        estimated_input_tokens: estimate.input_tokens,
        estimated_output_tokens: estimate.output_tokens,
        estimated_cost_usd: estimate.cost_usd,
        input_tokens: 0,
        output_tokens: 0,
        cost_usd: None,
        message: None,
        background: requested_by == Requester::Schedule,
        requests: 0,
        reasoning_tokens: 0,
        charged_cost_usd: None,
        cost_estimated: false,
        over_estimate: false,
        topics_message: None,
    }
}

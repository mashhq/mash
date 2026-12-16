//! Background annotation's routes: its state with the queue and spend, the
//! estimate a version is approved against, and the person's decisions
//! (approve, pause, resume, leave out, take back). A decision is typed and
//! never runs anything but the work the configuration already allows.
use super::{approved, configured, room, wanted};
use crate::annotations::{plan, writer};
use crate::{ApiError, App, AppError, Identity, json};
use axum::Json;
use axum::extract::{Extension, State, rejection::JsonRejection};
use mash_protocol::shared::protocol::annotations::Selection;
use mash_protocol::shared::protocol::annotations::background::{
    Change, Estimate, Exclusion, ExclusionKind, PausedBy, Request, State as Stand, Status,
};
use std::sync::atomic::Ordering;

/// Chats an estimate measures; the rest are counted at their average.
const MEASURED: i64 = 200;

pub(in crate::annotations) fn routes() -> aide::axum::ApiRouter<App> {
    use aide::axum::routing::post;
    aide::axum::ApiRouter::new()
        .api_route("/v1/annotations/background", post(status))
        .api_route("/v1/annotations/background/estimate", post(estimate))
        .api_route("/v1/annotations/background/change", post(change))
}

async fn status(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Request>, JsonRejection>,
) -> Result<Json<Status>, ApiError> {
    json(input)?;
    Ok(Json(status_of(&app, &identity).await?))
}

fn off(exclusions: Vec<Exclusion>) -> Status {
    Status {
        state: Stand::Off,
        service: None,
        model: None,
        annotator_version: writer::VERSION,
        idle_minutes: 0,
        approved: None,
        paused: None,
        resumes_at: None,
        sending: Vec::new(),
        ready: 0,
        active: 0,
        today: None,
        month: None,
        run: None,
        exclusions,
    }
}

/// The group's background annotation as it stands.
pub(crate) async fn status_of(app: &App, identity: &Identity) -> Result<Status, AppError> {
    let group = identity.group_id.as_str();
    let history = app.store.history();
    let exclusions = history.annotation_exclusions(group).await?;
    let Some((service, limits, background)) = configured(app, group) else {
        return Ok(off(exclusions));
    };
    let decided = history.background_decided(group).await?;
    let service = service.priced().await;
    let room = room(app, group, &limits, background, &service).await?;
    let nodes = crate::analytics::nodes(app, identity);
    let (ready, active) = history
        .background_backlog(&wanted(&nodes, group, &service.config, background))
        .await?;
    let sending = history.background_sending(group).await?;
    let run = crate::annotations::current(app, group, true).await?;
    let working = app
        .annotations
        .active(group)
        .is_some_and(|active| active.background);
    let state = if decided.paused.is_some() {
        Stand::Paused
    } else if !approved(&decided, &service.config) {
        Stand::Unapproved
    } else if room.resumes_at.is_some() {
        Stand::Limited
    } else if working || ready > 0 {
        Stand::Working
    } else {
        Stand::Waiting
    };
    Ok(Status {
        state,
        service: Some(service.config.host()),
        model: Some(service.config.model.clone()),
        annotator_version: writer::VERSION,
        idle_minutes: background.idle_minutes,
        approved: decided.approved,
        paused: decided.paused,
        resumes_at: room.resumes_at,
        sending,
        ready,
        active,
        today: Some(room.today),
        month: Some(room.month),
        run,
        exclusions,
    })
}

/// What a version and its limits are approved under: a change of either
/// needs a new approval.
fn token(
    config: &mash_protocol::shared::server::configuration::Annotation,
    background: mash_search::config::Background,
) -> String {
    blake3::hash(
        format!(
            "{}\0{}\0{}\0{}\0{}\0{}",
            writer::VERSION,
            config.model,
            writer::prompt_digest(),
            background.daily_token_limit,
            background.monthly_token_limit,
            background.idle_minutes
        )
        .as_bytes(),
    )
    .to_hex()
    .to_string()
}

async fn estimate(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Request>, JsonRejection>,
) -> Result<Json<Estimate>, ApiError> {
    json(input)?;
    let group = identity.group_id.as_str();
    let (service, limits, background) = configured(&app, group).ok_or_else(|| {
        AppError::configuration(
            "Background annotation is not set up for this group: its [annotation] group needs a background table with daily and monthly token limits.",
        )
    })?;
    let service = service.priced().await;
    let history = app.store.history();
    let nodes = crate::analytics::nodes(&app, &identity);
    let wanted = wanted(&nodes, group, &service.config, background);
    let (ready, active) = history.background_backlog(&wanted).await?;
    let sample = history.background_sample(&wanted, MEASURED).await?;
    let (mut input_tokens, mut output_tokens, mut measured) = (0, 0, 0);
    if !sample.is_empty() {
        let planned = plan::plan(
            &app,
            &identity,
            &service,
            &limits,
            &Selection {
                chats: Some(sample),
                ..Selection::default()
            },
            // Background runs place topic phrases but never rebuild topics:
            // that spend is the person's to approve in an estimate of their own.
            false,
        )
        .await?;
        input_tokens = planned.estimate.input_tokens;
        output_tokens = planned.estimate.output_tokens;
        measured = planned.estimate.selected;
    }
    let chats = ready + active;
    // The chats not measured are counted at the measured ones' average.
    let scale = |tokens: u64| {
        tokens
            .saturating_mul(chats)
            .checked_div(measured)
            .unwrap_or(0)
    };
    let (input_tokens, output_tokens) = (scale(input_tokens), scale(output_tokens));
    Ok(Json(Estimate {
        token: token(&service.config, background),
        annotator_version: writer::VERSION,
        model: service.config.model.clone(),
        service: service.config.host(),
        chats,
        measured,
        input_tokens,
        output_tokens,
        cost_usd: service
            .pricing
            .map(|price| price.cost(input_tokens, output_tokens)),
        daily_token_limit: background.daily_token_limit,
        monthly_token_limit: background.monthly_token_limit,
        idle_minutes: background.idle_minutes,
        days: (input_tokens + output_tokens).div_ceil(background.daily_token_limit.max(1)),
    }))
}

fn checked(app: &App, identity: &Identity, exclusion: &Exclusion) -> Result<(), AppError> {
    if exclusion.value.is_empty() || exclusion.value.len() > 4096 {
        return Err(AppError::usage("name what to leave out"));
    }
    match exclusion.kind {
        ExclusionKind::Chat => {
            if !crate::analytics::nodes(app, identity).contains(&exclusion.node_id) {
                return Err(AppError::usage("name the machine that holds the chat"));
            }
        }
        ExclusionKind::Project | ExclusionKind::Agent => {
            if !exclusion.node_id.is_empty() {
                return Err(AppError::usage("a project or agent names no machine"));
            }
        }
    }
    Ok(())
}

async fn change(
    State(app): State<App>,
    Extension(identity): Extension<Identity>,
    input: Result<Json<Change>, JsonRejection>,
) -> Result<Json<Status>, ApiError> {
    let change = json(input)?;
    let group = identity.group_id.as_str();
    let history = app.store.history();
    match &change {
        Change::Approve { token: given } => {
            let (service, _, background) = configured(&app, group).ok_or_else(|| {
                AppError::configuration("Background annotation is not set up for this group.")
            })?;
            if *given != token(&service.config, background) {
                return Err(AppError::conflict(
                    "The model, prompt or limits changed since that estimate. Estimate again before approving.",
                )
                .into());
            }
            history
                .approve_background(
                    group,
                    writer::VERSION,
                    &service.config.model,
                    &writer::prompt_digest(),
                )
                .await?;
        }
        Change::Pause {} => {
            history
                .pause_background(group, Some((PausedBy::Person, None)))
                .await?;
            // Chats in flight finish their requests; no more are admitted.
            if let Some(active) = app.annotations.active(group)
                && active.background
            {
                active.cancel.store(true, Ordering::SeqCst);
            }
        }
        Change::Resume {} => history.pause_background(group, None).await?,
        Change::Exclude { exclusion } | Change::Include { exclusion } => {
            checked(&app, &identity, exclusion)?;
            history
                .change_exclusion(group, exclusion, matches!(change, Change::Exclude { .. }))
                .await?;
        }
    }
    app.annotations.wake.notify_one();
    Ok(Json(status_of(&app, &identity).await?))
}

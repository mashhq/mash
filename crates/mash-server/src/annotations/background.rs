//! Background annotation: for a group whose configuration opted in with a
//! `background` table, the service keeps chapter notes and chat
//! annotations current by itself as chats go quiet. Nothing is sent unless
//! every safeguard allows it:
//!
//! - the person approved this version (annotator version, model and prompt)
//!   after its estimate; a new one waits for a new approval;
//! - it is not paused, by the person or by the service after a failure every
//!   request would meet (a refused key, no credit, a rate limit, five chats
//!   in a row), which pauses it with the reason;
//! - the day's and month's background spend, and the group's monthly limit,
//!   leave room for the chat's estimate; a chat no day's budget would fit is
//!   recorded as excluded instead;
//! - the chat has been quiet for the configured time, is not left out by the
//!   person, has no annotation of this version for its content, and was not
//!   annotated within that quiet time;
//! - the person's runs go first, and a forget wins: nothing is kept for a
//!   chat that is gone or tombstoned.
//!
//! Each chat is marked while it is sent; a service stopped in the middle
//! records those chats as failed when it starts again, so a request that
//! may have been charged is never sent again by itself. Work is done in
//! small runs, recorded like any other with `requested_by = schedule`.
use super::run::{self, Budget, Stopped};
use super::{plan, starting, writer};
use crate::{App, AppError, Identity};
use mash_history::history::{Decided, Wanted};
use mash_protocol::shared::protocol::annotations::background::{PausedBy, Spend};
use mash_protocol::shared::protocol::annotations::{Requester, Selection, Start};
use mash_protocol::shared::server::configuration::{Annotation, GroupAnnotation};
use std::time::Duration;

mod routes;
pub(super) use routes::routes;

/// How often a group is looked at when nothing wakes it.
const TICK: Duration = Duration::from_mins(1);
/// Chats one background run sends at most, per chat sent at once: small
/// runs, so a pause or the person's run waits little.
const PER_SLOT: u32 = 4;

/// Start background work for every group that opted in. Marks a stopped
/// service left are recorded first.
pub(crate) fn spawn(app: App) -> Option<tokio::task::JoinHandle<()>> {
    let groups: Vec<String> = app
        .annotations
        .config
        .as_ref()?
        .groups
        .iter()
        .filter(|(_, limits)| limits.background.is_some())
        .map(|(group, _)| group.clone())
        .collect();
    if groups.is_empty() {
        return None;
    }
    Some(tokio::spawn(work(app, groups)))
}

async fn work(app: App, groups: Vec<String>) {
    app.deployment.wait().await;
    for group in &groups {
        match app.store.history().recover_sending(group).await {
            Ok(0) => {}
            Ok(recorded) => tracing::warn!(
                group,
                recorded,
                "chats being annotated in the background when the service stopped were recorded as failed"
            ),
            Err(error) => {
                // Without recovery a chat might be sent again: stay idle.
                tracing::warn!(error = %error.error.message, "background annotation could not recover; it stays idle");
                return;
            }
        }
    }
    let tick = tick();
    loop {
        let mut worked = false;
        for group in &groups {
            match once(&app, group).await {
                Ok(sent) => worked |= sent,
                Err(error) => {
                    tracing::warn!(group, error = %error.error.message, "background annotation skipped a turn");
                }
            }
        }
        if !worked {
            tokio::select! {
                () = tokio::time::sleep(tick) => {}
                () = app.annotations.wake.notified() => {}
            }
        }
    }
}

/// The interval between looks; tests of a debug build may shorten it.
fn tick() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(millis) = std::env::var("MASH_TEST_BACKGROUND_TICK_MS")
        .ok()
        .and_then(|value| value.parse().ok())
    {
        return Duration::from_millis(millis);
    }
    TICK
}

/// The group's configuration for background work, when it opted in and
/// its key is set.
pub(super) fn configured(
    app: &App,
    group: &str,
) -> Option<(
    super::Service,
    GroupAnnotation,
    mash_search::config::Background,
)> {
    let (service, limits) = app.annotations.service(group).ok()?;
    let background = limits.background?;
    Some((service, limits, background))
}

/// The machine whose credential background runs are recorded under: the
/// group's first.
fn identity(app: &App, group: &str) -> Option<Identity> {
    app.nodes
        .current()
        .tokens
        .values()
        .filter(|identity| identity.group_id == group)
        .min_by(|a, b| a.node_id.cmp(&b.node_id))
        .cloned()
}

/// Whether the person approved the version the service sends with now.
pub(super) fn approved(decided: &Decided, config: &Annotation) -> bool {
    decided.approved.as_ref().is_some_and(|approval| {
        approval.annotator_version == writer::VERSION
            && approval.model == config.model
            && approval.prompt_digest == writer::prompt_digest()
    })
}

/// The day's and month's background spend against their limits, and the
/// tightest room left of those and the group's monthly limit.
pub(super) struct Room {
    pub(super) today: Spend,
    pub(super) month: Spend,
    pub(super) budget: Budget,
    /// When room comes back if none is left (milliseconds since the epoch).
    pub(super) resumes_at: Option<i64>,
}

/// The tightest room left. Room smaller than what a usual request may cost
/// at most (a chapter's whole input, and a chat pass's reply room for four
/// chapters with the reasoning limit, at listed prices where there are any)
/// counts as none: its requests would be refused, so no run is started for
/// them until the limit resets.
pub(super) async fn room(
    app: &App,
    group: &str,
    limits: &GroupAnnotation,
    background: mash_search::config::Background,
    service: &super::Service,
) -> Result<Room, AppError> {
    let input = mash_llm::spend::input_tokens(mash_llm::spend::count(
        mash_protocol::shared::protocol::annotations::CHAPTER_BUDGET,
    ));
    let reply = writer::chat::REPLY_ROOM
        + 4 * writer::chat::ROOM_PER_CHAPTER
        + u64::from(service.reasoning_headroom());
    let least = input + reply;
    let least_usd = service.pricing.map(|price| price.cost(input, reply));
    let history = app.store.history();
    let (day, month) = history.background_spend(group).await?;
    let all = history.annotation_spend(group).await?;
    let spend = |totals: mash_history::history::RunTotals, limit, cost_limit_usd| Spend {
        input_tokens: totals.input_tokens,
        output_tokens: totals.output_tokens,
        cost_usd: totals.cost_usd,
        cost_estimated: totals.cost_estimated,
        limit,
        cost_limit_usd,
    };
    let today = spend(
        day,
        background.daily_token_limit,
        background.daily_cost_limit_usd,
    );
    let month = spend(
        month,
        background.monthly_token_limit,
        background.monthly_cost_limit_usd,
    );
    let mut left = vec![
        (
            today.limit.saturating_sub(today.used()),
            "Background annotation's daily token limit",
            next(false),
        ),
        (
            month.limit.saturating_sub(month.used()),
            "Background annotation's monthly token limit",
            next(true),
        ),
    ];
    if let Some(limit) = limits.monthly_token_limit {
        left.push((
            limit.saturating_sub(all.input_tokens + all.output_tokens),
            "The group's monthly token limit",
            next(true),
        ));
    }
    let (mut budget, mut reached, mut resumes) = left
        .into_iter()
        .min_by_key(|(room, _, _)| *room)
        .unwrap_or((0, "", 0));
    // Dollars, where limits name them: what is left of the day's and the
    // month's, counted from charged amounts and listed-price estimates.
    let dollars = [
        (
            &today,
            "Background annotation's daily spend limit",
            next(false),
        ),
        (
            &month,
            "Background annotation's monthly spend limit",
            next(true),
        ),
    ]
    .into_iter()
    .filter_map(|(spend, what, at)| {
        let limit = spend.cost_limit_usd?;
        Some(((limit - spend.cost_usd.unwrap_or(0.0)).max(0.0), what, at))
    })
    .min_by(|a, b| a.0.total_cmp(&b.0));
    if budget < least {
        budget = 0;
    }
    if let Some((left, what, at)) = dollars
        && (left <= 0.0 || least_usd.is_some_and(|least| left < least))
    {
        (budget, reached, resumes) = (0, what, at);
    }
    Ok(Room {
        today,
        month,
        budget: Budget {
            limit: Some(budget),
            used: 0,
            reached: reached.to_owned(),
            largest: Some(background.daily_token_limit),
            background: true,
            cost_limit: dollars.map(|(left, what, _)| (left, what.to_owned())),
            // Background work is approved by version, within its limits.
            approved: None,
        },
        resumes_at: (budget == 0).then_some(resumes),
    })
}

/// The start of the next UTC month, or day, in milliseconds.
fn next(month: bool) -> i64 {
    let utc = jiff::tz::Offset::UTC;
    let today = utc.to_datetime(jiff::Timestamp::now()).date();
    let start = if month {
        today
            .first_of_month()
            .checked_add(jiff::Span::new().months(1))
    } else {
        today.checked_add(jiff::Span::new().days(1))
    };
    start
        .and_then(|date| utc.to_timestamp(date.to_datetime(jiff::civil::Time::midnight())))
        .map_or(i64::MAX, jiff::Timestamp::as_millisecond)
}

/// What background work wants of the group's chats now.
pub(super) fn wanted<'a>(
    nodes: &'a [String],
    group: &'a str,
    config: &'a Annotation,
    background: mash_search::config::Background,
) -> Wanted<'a> {
    Wanted {
        group,
        nodes,
        version: writer::VERSION,
        model: &config.model,
        idle_ms: i64::from(background.idle_minutes) * 60_000,
    }
}

/// One look at a group: send one small run if everything allows it.
/// Answers whether chats were sent, so the next look comes at once.
async fn once(app: &App, group: &str) -> Result<bool, AppError> {
    let Some((service, limits, background)) = configured(app, group) else {
        return Ok(false);
    };
    if app.annotations.active(group).is_some() {
        return Ok(false);
    }
    let history = app.store.history();
    let decided = history.background_decided(group).await?;
    if decided.paused.is_some() || !approved(&decided, &service.config) {
        return Ok(false);
    }
    let service = service.priced().await;
    let room = room(app, group, &limits, background, &service).await?;
    if room.resumes_at.is_some() {
        return Ok(false);
    }
    let Some(identity) = identity(app, group) else {
        return Ok(false);
    };
    let nodes = crate::analytics::nodes(app, &identity);
    let batch =
        i64::from(limits.concurrency.max(1) * PER_SLOT).min(i64::from(limits.max_chats_per_run));
    let chats = history
        .background_candidates(&wanted(&nodes, group, &service.config, background), batch)
        .await?;
    if chats.is_empty() {
        return Ok(false);
    }
    let selection = Selection {
        chats: Some(chats),
        ..Selection::default()
    };
    let planned = plan::plan(
        app, &identity, &service, &limits, &selection,
        // Background runs place topic phrases but never rebuild topics:
        // that spend is the person's to approve in an estimate of their own.
        false,
    )
    .await?;
    if planned.send.is_empty() && planned.exclude.is_empty() {
        return Ok(false);
    }
    let start = Start {
        selection,
        token: planned.estimate.token.clone(),
        requested_by: Requester::Schedule,
    };
    let (_, active) = match starting::begin(app, &identity, &service, &planned, &start).await {
        Ok(begun) => begun,
        // The person started a run first: theirs goes first.
        Err(error) if error.error.kind == crate::ErrorKind::Conflict => return Ok(false),
        Err(error) => return Err(error),
    };
    let progress = active.run.clone();
    let stopped = run::run(app.clone(), identity, service, planned, active, room.budget).await;
    match stopped {
        Some(Stopped::Service(reason)) => {
            history
                .pause_background(group, Some((PausedBy::Service, Some(&reason))))
                .await?;
            Ok(false)
        }
        Some(Stopped::Limit(_)) => Ok(false),
        // Straight on to the next run only when this one came to something.
        None => Ok(progress
            .lock()
            .is_ok_and(|run| run.done + run.failed + run.excluded > 0)),
    }
}

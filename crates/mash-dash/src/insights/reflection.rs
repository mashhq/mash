//! The monthly reflection: a period's facts with its saved writeup and how
//! its writing stands, and having Mashy write it.
//!
//! Mash is the only writer. Writing mirrors the interpretation path: Mashy
//! must be on, the key stays here, and the configured service gets the
//! measured context, at most ten read-only lookups (`conversation`) and one
//! correction, and one month is written once at a time (`writing`). Nothing
//! is retried beyond that, with one exception: when the page asked by itself
//! and the reply after the correction was still not a draft at all, Mashy
//! gets one fresh conversation (see [`Asked`]). Friction is never scored
//! again for it, and a writing the reader asked for is never retried. The reply is untrusted: Mash fills in what the
//! writeup claims about itself (period, revision, author) and saves it
//! through the Insights runtime's checks, which reject any citation the
//! period lacks. Writing is a derived cache of the reader's own history, not
//! a settings change, so any signed-in dashboard on an allowed origin may ask
//! for it.
mod areas;
mod conversation;
mod decisions;
mod model;
mod reply;
mod schema;
mod scoring;
pub(super) mod section;
#[cfg(test)]
mod tests;
mod topics;
mod writing;

pub(crate) use writing::Writings;

use crate::{AppError, Dash, assistant::Lookups};
use aide::axum::{
    ApiRouter,
    routing::{get_with, post_with},
};
use axum::{
    Json,
    extract::{
        Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    response::{IntoResponse, Response},
};
use mash_app::core::{self, Operation, insights, insights::reflection};
use std::sync::Arc;

const NEEDS_PERIOD: &str = "a reflection needs start, end and tz";

pub(super) fn routes(router: ApiRouter<Arc<Dash>>) -> ApiRouter<Arc<Dash>> {
    use crate::contract::{changes, reads};
    router
        .api_route(
            "/api/insights/reflection",
            get_with(
                show,
                reads::<Page>(
                    "/api/insights/reflection",
                    "A period's measured facts with its saved reflection writeup, current or stale, and whether Mashy is writing it or failed to. With no Mash Insights runtime it fails with recommended_action \"insights install\".",
                ),
            ),
        )
        .api_route(
            "/api/insights/reflection/writing",
            get_with(
                writing_route,
                reads::<WritingStatus>(
                    "/api/insights/reflection/writing",
                    "Only whether Mashy is writing the period's reflection or failed to, from this dashboard's memory: no history is read, so the page asks this while Mashy writes and reads the reflection again once the writing ends.",
                ),
            ),
        )
        .api_route(
            "/api/insights/time-zone",
            get_with(
                home_time_zone,
                reads::<mash_app::config::HomeTimeZone>(
                    "/api/insights/time-zone",
                    "The home time zone Your month counts months, days and hours in: [analytics] time_zone in this machine's configuration, else the zone this machine is set to, else UTC.",
                ),
            ),
        )
        .api_route(
            "/api/insights/reflection/generate",
            post_with(
                generate_route,
                changes::<writing::Writing>(
                    "/api/insights/reflection/generate",
                    "Have Mashy write and save the period's reflection with the configured model service: the measured context, at most ten read-only lookups and one correction. It is not retried, except that a writing the page asked for by itself (automatic) whose reply after the correction was still not a reflection draft gets one fresh conversation, without scoring friction again. Follow it with /api/insights/reflection/writing. Answers at once that the writing is under way; one month is written once at a time, at most two at once. Read the reflection again to follow it. Needs Mashy on.",
                ),
            ),
        )
}

/// The period a reflection covers, as the page names it.
#[derive(Clone, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReflectionPeriodRequest")]
struct Period {
    /// Inclusive start, RFC 3339 with an offset.
    start: String,
    /// Exclusive end, RFC 3339 with an offset.
    end: String,
    /// The IANA time zone local days and hours are counted in.
    tz: String,
}

/// A request to write a period's reflection.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "ReflectionWriteRequest")]
struct WriteRequest {
    /// Inclusive start, RFC 3339 with an offset.
    start: String,
    /// Exclusive end, RFC 3339 with an offset.
    end: String,
    /// The IANA time zone local days and hours are counted in.
    tz: String,
    /// The page asked by itself, on opening a month with nothing written,
    /// rather than the reader asking.
    #[serde(default)]
    automatic: bool,
}

/// Who asked for a month to be written, which decides whether a reply that
/// was not a draft at all gets one fresh conversation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Asked {
    /// The page, on opening a month with nothing written: one fresh
    /// conversation after a reply that was not a draft, since the reader did
    /// not choose to spend the first one.
    Automatically,
    /// The reader: never retried.
    ByReader,
}

/// The reflection, with how its writing stands.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReflectionPage")]
struct Page {
    #[serde(flatten)]
    reflection: reflection::Reflection,
    /// Mashy writing this month, or its last failure; null when neither.
    writing: Option<writing::Writing>,
}

/// How the month's writing stands, without the reflection.
#[derive(serde::Serialize, schemars::JsonSchema)]
#[schemars(rename = "ReflectionWritingStatus")]
struct WritingStatus {
    /// Mashy writing this month, or its last failure; null when neither.
    writing: Option<writing::Writing>,
}

async fn writing_route(
    State(state): State<Arc<Dash>>,
    input: Result<Query<Period>, QueryRejection>,
) -> Response {
    let Ok(Query(period)) = input else {
        return crate::json_result(Err(AppError::usage(NEEDS_PERIOD)));
    };
    match writing::key(&period) {
        Ok(_) => Json(WritingStatus {
            writing: state.reflections.of(&period),
        })
        .into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn show(
    State(state): State<Arc<Dash>>,
    input: Result<Query<Period>, QueryRejection>,
) -> Response {
    let Ok(Query(period)) = input else {
        return crate::json_result(Err(AppError::usage(NEEDS_PERIOD)));
    };
    let writing = state.reflections.of(&period);
    match read(&state, period).await {
        Ok(mut reflection) => {
            // The page draws a topic icon on every item: where Mashy chose
            // none, the nearest of the list by the installed model.
            reflection::draw_icons(&state.paths, &mut reflection).await;
            Json(Page {
                reflection,
                writing,
            })
            .into_response()
        }
        Err(error) => crate::json_result(Err(error)),
    }
}

/// The zone every device's Your month uses, so a month is the same month
/// wherever it is read.
async fn home_time_zone(State(state): State<Arc<Dash>>) -> Response {
    let path = state.paths.config.clone();
    let zone = tokio::task::spawn_blocking(move || {
        mash_app::config::load(path.as_deref()).map(|config| config.analytics.home_time_zone())
    })
    .await
    .unwrap_or_else(|_| Err(AppError::internal("read the home time zone")));
    match zone {
        Ok(zone) => Json(zone).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn generate_route(
    State(state): State<Arc<Dash>>,
    input: Result<Json<WriteRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = input else {
        return crate::json_result(Err(AppError::usage(NEEDS_PERIOD)));
    };
    let period = Period {
        start: request.start,
        end: request.end,
        tz: request.tz,
    };
    let asked = if request.automatic {
        Asked::Automatically
    } else {
        Asked::ByReader
    };
    match writing::start(state, period, asked).await {
        Ok(writing) => Json(writing).into_response(),
        Err(error) => crate::json_result(Err(error)),
    }
}

async fn read(state: &Dash, period: Period) -> Result<reflection::Reflection, AppError> {
    let request = insights::analysis::Options {
        selection: insights::analysis::Selection {
            start: Some(period.start),
            end: Some(period.end),
            ..insights::analysis::Options::reflection().selection
        },
        time_zone: Some(period.tz),
        ..insights::analysis::Options::reflection()
    };
    let answer = execute(
        state,
        insights::Request::Analysis(insights::analysis::Query {
            nodes: None,
            request,
        }),
    )
    .await?;
    match answer {
        insights::Response::Analysis(result) => match *result {
            insights::analysis::Result::ReflectionResult(reflection) => Ok(*reflection),
            _ => Err(unexpected()),
        },
        _ => Err(unexpected()),
    }
}

/// Read the month and, unless it is already written or has no chats, have
/// Mashy write it.
async fn generate(
    state: &Dash,
    period: Period,
    asked: Asked,
) -> Result<reflection::Reflection, AppError> {
    let key = writing::key(&period)?;
    let offset = zone_offset(&period, key.0);
    let (configuration, assistant, token) = super::interpret::assistant(state).await?;
    let month = reflection::Period {
        start: period.start.clone(),
        end: period.end.clone(),
        time_zone: period.tz.clone(),
    };
    let mut current = read(state, period).await?;
    if current.writeup_state == reflection::WriteupState::Current {
        return Ok(current);
    }
    if current.context.read.chats == 0 {
        return Err(AppError::usage(
            "This month has no chats to reflect on, so Mashy was not asked.",
        ));
    }
    // Friction is counted only when a month is written, never on a page view.
    if let Some(decisions) = &configuration.decisions {
        current.context =
            Box::new(decisions::judge(state, month, decisions, *current.context, None).await?);
    }
    // Wait for a free turn with the model rather than fail: the page asks
    // without the reader clicking, and the questions ahead are bounded.
    let _permit = state
        .questions
        .acquire()
        .await
        .map_err(|_| AppError::internal("the model queue closed"))?;
    let node = configuration
        .shared
        .as_ref()
        .map_or_else(|| "local".to_owned(), |shared| shared.node_id.clone());
    let mut writer = conversation::Writer {
        state,
        assistant: &assistant,
        token: &token,
        lookups: Lookups::new(key.0, key.1, offset, node.clone()),
    };
    // The friction counted above is reused as it is: a fresh conversation
    // asks the model again and never the decision service.
    let unwritten = match conversation::write(&mut writer, &current.context, &writing::now()).await
    {
        Ok(reflection) => return Ok(reflection),
        Err(unwritten) => unwritten,
    };
    if !(unwritten.unreadable && asked == Asked::Automatically) {
        return Err(unwritten.error);
    }
    tracing::info!(
        "Mashy's reflection reply was not a draft; writing once more in a fresh conversation"
    );
    writer.lookups = Lookups::new(key.0, key.1, offset, node);
    conversation::write(&mut writer, &current.context, &writing::now())
        .await
        .map_err(|unwritten| unwritten.error)
}

/// How far the month's time zone is ahead of UTC at its start, in minutes,
/// which Mashy's lookups tell dates and times in; the offset the start is
/// written with when this build does not know the zone.
fn zone_offset(period: &Period, start: jiff::Timestamp) -> i32 {
    jiff::tz::TimeZone::get(&period.tz).map_or_else(
        |_| utc_offset(&period.start),
        |zone| zone.to_offset(start).seconds() / 60,
    )
}

/// The offset an RFC 3339 time is written with, in minutes.
fn utc_offset(time: &str) -> i32 {
    let Some(tail) = time.get(time.len().saturating_sub(6)..) else {
        return 0;
    };
    let sign = match tail.as_bytes().first() {
        Some(b'+') => 1,
        Some(b'-') => -1,
        _ => return 0,
    };
    let hours: i32 = tail
        .get(1..3)
        .and_then(|text| text.parse().ok())
        .unwrap_or(0);
    let minutes: i32 = tail
        .get(4..6)
        .and_then(|text| text.parse().ok())
        .unwrap_or(0);
    sign * (hours * 60 + minutes)
}

/// Keep a writeup, through the Insights runtime's checks.
async fn save(
    state: &Dash,
    writeup: reflection::Writeup,
) -> Result<reflection::Reflection, AppError> {
    let saved = execute(
        state,
        insights::Request::ReflectionSave(Box::new(reflection::Save {
            nodes: None,
            writeup: Box::new(writeup),
        })),
    )
    .await?;
    match saved {
        insights::Response::Reflection(reflection) => Ok(*reflection),
        _ => Err(unexpected()),
    }
}

async fn execute(state: &Dash, request: insights::Request) -> Result<insights::Response, AppError> {
    match core::execute(core::Request {
        paths: state.paths.clone(),
        operation: Operation::Analytics(request),
    })
    .await?
    {
        core::Response::Analytics(answer) => Ok(answer),
        _ => Err(unexpected()),
    }
}

fn unexpected() -> AppError {
    AppError::internal("unexpected reflection answer")
}

//! Reflection on a period: read the period's dialogue, interruption counts
//! and memory from the service and hand them to Mash Insights, which measures the facts
//! and checks, keeps and serves a writeup. Nothing is decided here.
//!
//! Reading a month's dialogue takes seconds, so Insights keeps the facts it
//! measured under the service's fingerprint of the period's history, and is
//! asked for them first: while the fingerprint is unchanged, nothing is read.
#[path = "reflection_fingerprint.rs"]
mod fingerprint;
#[path = "reflection_icons.rs"]
mod icons;
pub use icons::draw as draw_icons;
#[path = "reflection_memory.rs"]
mod memory;
#[path = "reflection_scores.rs"]
mod scores;
#[path = "reflection_types.rs"]
mod types;
#[path = "reflection_writeup.rs"]
mod writeup;
use super::{analysis, runtime, types::ProcessRequest};
use crate::{AppError, analytics, config::ResolvedConfig};
pub use memory::{
    ChangedMind, CitedMessage, CitedRecord, EndedRecord, LeanedOn, MemoryFacts, MemoryKind,
    MemoryLink, MemoryRead, MemoryRow, MemoryRows, RecordEvidence, SettledProject,
};
pub use scores::*;
use std::collections::BTreeMap;
pub use types::*;
pub use writeup::*;

/// Interruption markers are written by the agent application, so a text
/// selection leaves them out; count them per chat in the service instead.
const INTERRUPTIONS: &str = "SELECT source_id, chat_id, count(*) AS interruptions FROM messages \
     WHERE role = 'user' AND created_at >= CAST($from AS TIMESTAMPTZ) \
     AND created_at < CAST($to AS TIMESTAMPTZ) \
     AND content LIKE '[Request interrupted by user%' GROUP BY source_id, chat_id";
const MAX_INTERRUPTED_CHATS: u32 = 10_000;

impl analysis::Action {
    /// Whether this action is a reflection, answered by its own runtime operation.
    pub const fn reflects(self) -> bool {
        matches!(self, Self::Reflection)
    }
}

impl analysis::Options {
    /// A reflection with every other setting at its default; set the period.
    pub fn reflection() -> Self {
        Self {
            action: analysis::Action::Reflection,
            unit: analysis::Unit::default(),
            text: analysis::Text::default(),
            selection: analysis::Selection::default(),
            sample_size: None,
            seed: 0,
            limits: analysis::Limits::default(),
            topic_count: analysis::topic_count(),
            group_count: analysis::GroupCount::default(),
            embeddings: analysis::Embeddings::default(),
            controls: analysis::Controls::default(),
            timeline: None,
            time_zone: None,
        }
    }
}

/// The period's facts and its saved writeup, if any.
pub(super) async fn run(
    configuration: &ResolvedConfig,
    query: analysis::Query,
) -> Result<Reflection, AppError> {
    let period = period(&query.request)?;
    reflect(configuration, query.nodes, period, None, None, None).await
}

/// The period's facts with a decision service's scores, kept with them.
pub(super) async fn scored(
    configuration: &ResolvedConfig,
    request: Scored,
) -> Result<Reflection, AppError> {
    let nodes = request
        .scope
        .as_ref()
        .map_or(request.nodes, |scope| scope.nodes.clone());
    reflect(
        configuration,
        nodes,
        request.period,
        None,
        Some(Box::new(request.pushback)),
        request.scope,
    )
    .await
}

/// Read or validate a report's reflection with one scope across all inputs.
pub async fn scoped(
    configuration: &ResolvedConfig,
    scope: super::documents::Scope,
    period: Period,
    writeup: Option<Box<Writeup>>,
    pushback: Option<Box<Pushback>>,
) -> Result<Reflection, AppError> {
    reflect(
        configuration,
        scope.nodes.clone(),
        period,
        writeup,
        pushback,
        Some(scope),
    )
    .await
}

/// Every report section reads the same filters for dialogue, memory and counts.
pub(super) async fn report_input(
    configuration: &ResolvedConfig,
    prepared: &super::documents::PreparedDocument,
) -> Result<super::document_sections::Input, AppError> {
    let definition = &prepared.report.definition;
    let scope = &definition.scope;
    let query_scope = scope.query_scope(&prepared.period)?;
    let memory_scope = scope.memory_scope(&prepared.period)?;
    let (_, selection) = reading(&prepared.period, Some(scope))?;
    let (dataset, memory, interruptions) = tokio::join!(
        super::source(configuration, scope.nodes.clone(), Some(selection)),
        memory::read(
            configuration,
            scope.nodes.clone(),
            &prepared.period,
            memory_scope
        ),
        interruptions(
            configuration,
            scope.nodes.clone(),
            &prepared.period,
            Some(query_scope)
        ),
    );
    Ok(super::document_sections::Input {
        definition: definition.clone(),
        period: prepared.period.clone(),
        dataset: dataset?,
        memory,
        interruptions: interruptions?,
    })
}

/// The period's candidate prompts for a decision service.
pub(super) async fn prompts(
    configuration: &ResolvedConfig,
    request: Prompts,
) -> Result<Candidates, AppError> {
    let nodes = request
        .scope
        .as_ref()
        .map_or(request.nodes, |scope| scope.nodes.clone());
    let (options, selection) = reading(&request.period, request.scope.as_ref())?;
    if let Some(expected) = &request.expected_source_revision {
        super::current(configuration, nodes.clone(), expected).await?;
    }
    let dataset = super::source(configuration, nodes.clone(), Some(selection)).await?;
    let result = runtime::invoke(
        configuration,
        ProcessRequest::ReflectionPrompts {
            scope: request.scope,
            dataset,
            period: request.period,
            limit: request.limit,
            nodes: nodes.clone(),
            scorer: request.scorer,
        },
        options.limits.timeout_ms,
    )
    .await?;
    if let Some(expected) = &request.expected_source_revision {
        super::current(configuration, nodes, expected).await?;
    }
    Ok(result)
}

/// Check a writeup against its period's history and keep it.
pub(super) async fn save(
    configuration: &ResolvedConfig,
    request: Save,
) -> Result<Reflection, AppError> {
    let period = request.writeup.period.clone();
    reflect(
        configuration,
        request.nodes,
        period,
        Some(request.writeup),
        None,
        None,
    )
    .await
}

/// How a reflection reads its period: its options and dialogue selection.
fn reading(
    period: &Period,
    scope: Option<&super::documents::Scope>,
) -> Result<(analysis::Options, analytics::Selection), AppError> {
    if let Some(scope) = scope {
        scope.validate()?;
    }
    let options = analysis::Options {
        selection: scope.map_or_else(
            || analysis::Selection {
                start: Some(period.start.clone()),
                end: Some(period.end.clone()),
                ..analysis::Selection::default()
            },
            |scope| scope.selection(period),
        ),
        time_zone: Some(period.time_zone.clone()),
        ..analysis::Options::reflection()
    };
    let mut selection = analysis::selection(&options)?;
    selection.text = Some(analytics::Text::Dialogue);
    Ok((options, selection))
}

async fn reflect(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    period: Period,
    writeup: Option<Box<Writeup>>,
    pushback: Option<Box<Pushback>>,
    scope: Option<super::documents::Scope>,
) -> Result<Reflection, AppError> {
    let (options, selection) = reading(&period, scope.as_ref())?;
    let query_scope = scope
        .as_ref()
        .map(|scope| scope.query_scope(&period))
        .transpose()?;
    let (Some(start), Some(end)) = (selection.start, selection.end) else {
        return Err(AppError::usage("a reflection's period needs its bounds"));
    };
    // The month's memory is part of what the facts read, so of the
    // fingerprint they are kept under.
    let named = |history: Option<String>, memory: Option<&MemoryRows>| {
        history.map(|history| format!("{history}:{}", memory::term(memory)))
    };
    let memory_scope = scope
        .as_ref()
        .map(|scope| scope.memory_scope(&period))
        .transpose()?
        .flatten();
    let held = memory::read(configuration, nodes.clone(), &period, memory_scope.clone()).await;
    let mut before = named(
        fingerprint::fingerprint(
            configuration,
            nodes.clone(),
            start,
            end,
            query_scope.clone(),
        )
        .await,
        held.as_ref(),
    );
    if let Some(fingerprint) = before.clone() {
        match kept(
            configuration,
            &period,
            nodes.clone(),
            fingerprint,
            &options,
            scope.clone(),
        )
        .await
        {
            // Saving checks the writeup against the history itself, and
            // scores are kept only with facts read from the history.
            Ok(Some(reflection)) if writeup.is_none() && pushback.is_none() => {
                return Ok(reflection);
            }
            Ok(_) => {}
            // A runtime from before kept facts: read the period as it expects.
            Err(_) => before = None,
        }
    }
    let dataset = super::source(configuration, nodes.clone(), Some(selection)).await?;
    let expected = dataset.source_revision.clone();
    let interruptions =
        interruptions(configuration, nodes.clone(), &period, query_scope.clone()).await?;
    let memory = memory::read(configuration, nodes.clone(), &period, memory_scope).await;
    // Keep the facts only under a fingerprint that held while they were read.
    let fingerprint = match before {
        Some(before) => named(
            fingerprint::fingerprint(configuration, nodes.clone(), start, end, query_scope).await,
            memory.as_ref(),
        )
        .filter(|after| *after == before),
        None => None,
    };
    let answer: analysis::Result = runtime::invoke(
        configuration,
        ProcessRequest::Reflection {
            scope,
            dataset,
            period,
            nodes,
            interruptions,
            writeup,
            fingerprint,
            pushback,
            memory,
        },
        options.limits.timeout_ms,
    )
    .await?;
    let analysis::Result::ReflectionResult(reflection) = answer else {
        return Err(AppError::usage(
            "Mash Insights answered a reflection with another result",
        ));
    };
    if reflection.context.source_revision != expected {
        return Err(AppError::usage(
            "Mash Insights answered a reflection on different history",
        ));
    }
    // No check that history is still current afterwards, unlike other
    // analyses: the revision covers every machine's history and moves with any
    // indexing, so on a computer in use the check failed every read. The facts
    // come from one consistent read and name its revision and the period's
    // own fingerprint, by which a saved writeup is judged.
    Ok(*reflection)
}

/// The period's kept facts and writeup, if Insights holds them for `fingerprint`.
async fn kept(
    configuration: &ResolvedConfig,
    period: &Period,
    nodes: Option<Vec<String>>,
    fingerprint: String,
    options: &analysis::Options,
    scope: Option<super::documents::Scope>,
) -> Result<Option<Reflection>, AppError> {
    let answer: Option<analysis::Result> = runtime::invoke(
        configuration,
        ProcessRequest::ReflectionFacts {
            scope,
            period: period.clone(),
            nodes,
            fingerprint,
        },
        options.limits.timeout_ms,
    )
    .await?;
    match answer {
        None => Ok(None),
        Some(analysis::Result::ReflectionResult(reflection)) => Ok(Some(*reflection)),
        Some(_) => Err(AppError::usage(
            "Mash Insights answered kept reflection facts with another result",
        )),
    }
}

pub(super) fn period(options: &analysis::Options) -> Result<Period, AppError> {
    let selection = &options.selection;
    match (&selection.start, &selection.end, &options.time_zone) {
        (Some(start), Some(end), Some(time_zone)) => Ok(Period {
            start: start.clone(),
            end: end.clone(),
            time_zone: time_zone.clone(),
        }),
        _ => Err(AppError::usage(
            "reflection requires selection.start, selection.end and time_zone",
        )),
    }
}

async fn interruptions(
    configuration: &ResolvedConfig,
    nodes: Option<Vec<String>>,
    period: &Period,
    selection: Option<analytics::QueryScope>,
) -> Result<Option<Vec<InterruptedChat>>, AppError> {
    let result = crate::shared::client::analytics::query(
        super::super::required_shared(configuration)?,
        &analytics::Query {
            nodes,
            selection,
            sql: INTERRUPTIONS.into(),
            parameters: BTreeMap::from([
                ("from".into(), analytics::Scalar::Text(period.start.clone())),
                ("to".into(), analytics::Scalar::Text(period.end.clone())),
            ]),
            limits: analytics::Limits {
                max_rows: MAX_INTERRUPTED_CHATS,
                max_bytes: 4_000_000,
                timeout_ms: 30_000,
            },
        },
    )
    .await?;
    if result.truncated {
        // A partial count would read as fewer interruptions than there were.
        return Ok(None);
    }
    result
        .rows
        .into_iter()
        .map(|row| interrupted_chat(&row))
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn interrupted_chat(row: &[analytics::Scalar]) -> Result<InterruptedChat, AppError> {
    let count = match row.get(2) {
        Some(analytics::Scalar::Integer(value)) => u64::try_from(*value).ok(),
        Some(analytics::Scalar::Text(value)) => value.parse().ok(),
        _ => None,
    };
    match (row.first(), row.get(1), count) {
        (
            Some(analytics::Scalar::Text(source_id)),
            Some(analytics::Scalar::Text(chat_id)),
            Some(count),
        ) if count > 0 => Ok(InterruptedChat {
            source_id: source_id.clone(),
            chat_id: chat_id.clone(),
            count,
        }),
        _ => Err(AppError::usage(
            "the service returned an invalid interruption count",
        )),
    }
}

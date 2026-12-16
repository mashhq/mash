//! Canonical selection, isolated inference and source-freshness checks for Themes.
#[path = "analysis_controls.rs"]
mod controls;
#[path = "analysis_metadata.rs"]
mod metadata;
#[path = "analysis_timeline.rs"]
mod timeline;
#[path = "analysis_timeline_validation.rs"]
mod timeline_validation;
#[path = "analysis_types.rs"]
mod types;
use super::{embeddings, runtime, types::ProcessRequest};
use crate::{AppError, config::ResolvedConfig};
pub use controls::*;
pub use metadata::*;
use std::path::Path;
pub use timeline::*;
pub use types::*;

pub(super) async fn run(
    configuration: &ResolvedConfig,
    models: &Path,
    query: Query,
) -> std::result::Result<Result, AppError> {
    validate(&query.request)?;
    if query.request.action.reflects() {
        return super::reflection::run(configuration, query)
            .await
            .map(|reflection| Result::ReflectionResult(Box::new(reflection)));
    }
    let selection = selection(&query.request)?;
    let dataset = super::source(configuration, query.nodes.clone(), Some(selection)).await?;
    let source_revision = dataset.source_revision.clone();
    let batch = prepare_embeddings(configuration, models, &dataset, &query.request).await?;
    let timeout = query.request.limits.timeout_ms;
    let action = query.request.action;
    let result: Result = runtime::invoke(
        configuration,
        ProcessRequest::Analysis {
            dataset,
            request: query.request,
            embedding_batch: batch,
        },
        timeout,
    )
    .await?;
    validate_result(&result, action, &source_revision)?;
    super::current(configuration, query.nodes, &source_revision).await?;
    Ok(result)
}

pub(super) async fn prepare_embeddings(
    configuration: &ResolvedConfig,
    models: &Path,
    dataset: &crate::analytics::Dataset,
    options: &Options,
) -> std::result::Result<Option<embeddings::Batch>, AppError> {
    if !options.controls.requires_embeddings(options.action) {
        return Ok(None);
    }
    let mut request = options.clone();
    request.action = Action::Prepare;
    request.timeline = None;
    let prepared: Result = runtime::invoke(
        configuration,
        ProcessRequest::Analysis {
            dataset: dataset.clone(),
            request,
            embedding_batch: None,
        },
        options.limits.timeout_ms,
    )
    .await?;
    validate_result(&prepared, Action::Prepare, &dataset.source_revision)?;
    let Result::Prepare {
        units, guidance, ..
    } = prepared
    else {
        return Err(AppError::usage(
            "Mash Insights returned invalid prepared units",
        ));
    };
    let input = embeddings::Input {
        texts: units
            .into_iter()
            .map(|unit| embeddings::Text {
                fingerprint: unit.fingerprint,
                content: unit.content,
            })
            .chain(guidance.into_iter().map(|text| embeddings::Text {
                fingerprint: text.fingerprint,
                content: text.content,
            }))
            .collect(),
        device: options.embeddings.device,
        accelerated: None,
    };
    embeddings::isolated(models, configuration, input, options.limits.timeout_ms)
        .await
        .map(Some)
}

pub(super) fn selection(
    options: &Options,
) -> std::result::Result<crate::analytics::Selection, AppError> {
    let input = &options.selection;
    let timestamp = |value: &str| {
        value
            .parse::<jiff::Timestamp>()
            .map(jiff::Timestamp::as_millisecond)
            .map_err(|_| AppError::usage("analysis dates must include a valid time zone"))
    };
    let selection = crate::analytics::Selection {
        text: Some(match options.text {
            Text::User => crate::analytics::Text::User,
            Text::Dialogue => crate::analytics::Text::Dialogue,
        }),
        chats: input.chats.as_ref().map(|items| {
            items
                .iter()
                .map(|item| crate::analytics::ChatRef {
                    source_id: item.source_id.clone(),
                    chat_id: item.chat_id.clone(),
                })
                .collect()
        }),
        turns: input.turns.as_ref().map(|items| {
            items
                .iter()
                .map(|item| crate::analytics::TurnRef {
                    source_id: item.source_id.clone(),
                    chat_id: item.chat_id.clone(),
                    turn_id: item.turn_id.clone(),
                })
                .collect()
        }),
        start: input.start.as_deref().map(timestamp).transpose()?,
        end: input.end.as_deref().map(timestamp).transpose()?,
        projects: input.projects.clone(),
        agents: input.agents.clone(),
        exporters: input.exporters.clone(),
        sources: input.sources.clone(),
        exclude_subagents: input.exclude_subagents || options.controls.exclude_subagents,
        topics: input.topics.clone(),
        subjects: input.subjects.clone(),
    };
    selection.validate()?;
    Ok(selection)
}

pub(super) fn validate(options: &Options) -> std::result::Result<(), AppError> {
    if options.action.reflects() {
        return super::reflection::period(options).map(|_| ());
    }
    if options
        .time_zone
        .as_deref()
        .is_some_and(|name| !crate::platform::time_zone::is_time_zone(name))
    {
        return Err(AppError::usage(
            "time_zone must be an IANA time zone name such as \"Europe/Berlin\" or \"UTC\"",
        ));
    }
    if let Some(timeline) = &options.timeline {
        timeline.validate(options.action)?;
    }
    if !(1..=100_000).contains(&options.limits.max_units)
        || !(1..=64_000_000).contains(&options.limits.max_text_bytes)
        || !(1..=120_000).contains(&options.limits.timeout_ms)
        || !(1024..=16_000_000).contains(&options.limits.max_response_bytes)
        || matches!(options.topic_count, GroupCount::Fixed(value) if !(1..=50).contains(&value))
        || matches!(options.group_count, GroupCount::Fixed(value) if !(1..=50).contains(&value))
        || options
            .sample_size
            .is_some_and(|value| !(1..=100_000).contains(&value))
        || (options.selection.turns.is_some() && options.unit != Unit::Turn)
        || (options.controls.acknowledgement_mode == AcknowledgementMode::Context
            && options.unit != Unit::Turn)
    {
        return Err(AppError::usage("invalid analytical selection or limits"));
    }
    if matches!(options.topic_count, GroupCount::Automatic(_))
        && options.controls.topic_algorithm != TopicAlgorithm::Bertopic
        && options.controls.categories.is_empty()
    {
        return Err(AppError::usage(
            "automatic topic counts require BERTopic or supplied categories",
        ));
    }
    options
        .controls
        .validate(options.action, &options.group_count)?;
    selection(options).map(|_| ())
}

fn validate_result(
    result: &Result,
    action: Action,
    expected: &str,
) -> std::result::Result<(), AppError> {
    let valid = match (result, action) {
        (
            Result::Preview {
                source_revision, ..
            },
            Action::Preview,
        )
        | (
            Result::Prepare {
                source_revision, ..
            },
            Action::Prepare,
        ) => source_revision == expected,
        (
            Result::Topics {
                format_version: 1,
                provenance,
                ..
            },
            Action::Topics,
        )
        | (
            Result::Clusters {
                format_version: 1,
                provenance,
                ..
            },
            Action::Clusters,
        ) => provenance.source_revision == expected,
        _ => false,
    };
    if !valid {
        return Err(AppError::usage(
            "analysis result does not match the requested operation and source revision",
        ));
    }
    result.validate_timeline()?;
    Ok(())
}

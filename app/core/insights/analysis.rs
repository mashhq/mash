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
use super::{embeddings, reports, runtime, types::ProcessRequest};
use crate::{AppError, config::ResolvedConfig};
pub use controls::*;
pub use metadata::*;
use std::path::Path;
pub use timeline::*;
pub use types::*;

pub(super) async fn run(
    configuration: &ResolvedConfig,
    database: &Path,
    models: &Path,
    query: Query,
) -> std::result::Result<Result, AppError> {
    validate(&query.request)?;
    let selection = selection(&query.request)?;
    let snapshot = source(configuration, database, query.scope, selection.clone()).await?;
    let snapshot_id = snapshot.snapshot_id.clone();
    let batch =
        prepare_embeddings(configuration, database, models, &snapshot, &query.request).await?;
    let timeout = query.request.limits.timeout_ms;
    let action = query.request.action;
    let result: Result = runtime::invoke(
        &configuration.analytics.executable,
        &reports::directory(database),
        ProcessRequest::Analysis {
            snapshot,
            request: query.request,
            embedding_batch: batch,
        },
        timeout,
    )
    .await?;
    validate_result(&result, action, &snapshot_id)?;
    current(
        configuration,
        database,
        query.scope,
        selection,
        &snapshot_id,
    )
    .await?;
    Ok(result)
}

pub(super) async fn prepare_embeddings(
    configuration: &ResolvedConfig,
    database: &Path,
    models: &Path,
    snapshot: &crate::analytics::Snapshot,
    options: &Options,
) -> std::result::Result<Option<embeddings::Batch>, AppError> {
    if !options.controls.requires_embeddings(options.action) {
        return Ok(None);
    }
    let mut request = options.clone();
    request.action = Action::Prepare;
    request.timeline = None;
    let prepared: Result = runtime::invoke(
        &configuration.analytics.executable,
        &reports::directory(database),
        ProcessRequest::Analysis {
            snapshot: snapshot.clone(),
            request,
            embedding_batch: None,
        },
        options.limits.timeout_ms,
    )
    .await?;
    validate_result(&prepared, Action::Prepare, &snapshot.snapshot_id)?;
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
        text: match options.text {
            Text::User => crate::analytics::Text::User,
            Text::Dialogue => crate::analytics::Text::Dialogue,
        },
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
        sources: input.sources.clone(),
    };
    selection.validate()?;
    Ok(selection)
}

pub async fn source(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: super::Scope,
    selection: crate::analytics::Selection,
) -> std::result::Result<crate::analytics::Snapshot, AppError> {
    if scope == super::Scope::Shared {
        return crate::shared::client::analytics::source_selected(
            super::super::required_shared(configuration)?,
            &selection,
        )
        .await;
    }
    let database = database.to_path_buf();
    let node = configuration
        .shared
        .as_ref()
        .map_or_else(|| "local".to_owned(), |shared| shared.node_id.clone());
    let policy = configuration.redaction.output();
    crate::blocking(move || {
        crate::analytics::snapshot_selected(&database, &node, policy, &selection)
    })
    .await
}

pub(super) async fn current(
    configuration: &ResolvedConfig,
    database: &Path,
    scope: super::Scope,
    selection: crate::analytics::Selection,
    expected: &str,
) -> std::result::Result<(), AppError> {
    if source(configuration, database, scope, selection)
        .await?
        .snapshot_id
        != expected
    {
        return Err(AppError::new(
            9,
            crate::ErrorKind::SourceChanged,
            "History changed while this analysis was running. Run it again for current results.",
            false,
        ));
    }
    Ok(())
}

pub(super) fn validate(options: &Options) -> std::result::Result<(), AppError> {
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
    snapshot: &str,
) -> std::result::Result<(), AppError> {
    let valid = match (result, action) {
        (Result::Preview { snapshot_id, .. }, Action::Preview)
        | (Result::Prepare { snapshot_id, .. }, Action::Prepare) => snapshot_id == snapshot,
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
        ) => provenance.snapshot_id == snapshot,
        _ => false,
    };
    if !valid {
        return Err(AppError::usage(
            "analysis result does not match the requested operation and snapshot",
        ));
    }
    result.validate_timeline()?;
    Ok(())
}

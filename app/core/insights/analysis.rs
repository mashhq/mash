//! Canonical selection, isolated inference and source-freshness checks for Themes.
#[path = "analysis_types.rs"]
mod types;
use super::{embeddings, runtime, types::ProcessRequest};
use crate::{AppError, config::ResolvedConfig};
pub use mash_protocol::insights::analysis::*;
use std::path::Path;
pub use types::*;

pub(super) async fn run(
    configuration: &ResolvedConfig,
    models: &Path,
    query: Query,
) -> std::result::Result<Result, AppError> {
    validate(&query.request)?;
    if query
        .request
        .controls
        .uses_retired_topic_model(query.request.action)
    {
        return Err(AppError::usage(
            "NMF and LDA topic fitting has been retired. Existing saved results remain readable.",
        ));
    }
    if query.request.action.reflects() {
        return super::reflection::run(configuration, query)
            .await
            .map(|reflection| Result::ReflectionResult(Box::new(reflection)));
    }
    if query
        .request
        .controls
        .uses_retired_catalog_fit(query.request.action)
    {
        return Err(AppError::schema(
            "Ad-hoc topic and cluster fitting has retired. Read the stored hierarchy with analyze_history request.action=stored_topics, or open Themes. Existing saved results keep their original methods and labels.",
        ));
    }
    if query.request.action == Action::Prepare && configuration.analytics.executable.is_none() {
        let nodes = query.nodes.clone();
        let result = runtime::prepare(configuration, query).await?;
        let Result::Prepare {
            source_revision, ..
        } = &result
        else {
            return Err(AppError::usage(
                "Mash Insights returned invalid prepared units",
            ));
        };
        // A real service revision read, not a result compared with itself.
        super::current(configuration, nodes, source_revision).await?;
        return Ok(result);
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
    if options.controls.uses_retired_topic_model(options.action) {
        return Err(AppError::usage(
            "NMF and LDA topic fitting has been retired. Existing saved results remain readable.",
        ));
    }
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

pub(super) use mash_protocol::insights::analysis::validation::selection;

pub(super) fn validate(options: &Options) -> std::result::Result<(), AppError> {
    if options.action.reflects() {
        return super::reflection::period(options).map(|_| ());
    }
    mash_protocol::insights::analysis::validation::validate(options)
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

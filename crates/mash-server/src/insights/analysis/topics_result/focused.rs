//! Semantic focus precedes the genuine lexical fit; provenance keeps the request.
#[cfg(test)]
mod tests;

use super::{Context, Run, fit_prepared, metadata};
use crate::insights::analysis::{
    prepare::Prepared,
    semantic,
    topics::{Error, Work},
};
use mash_protocol::insights::{
    analysis::{Action, EmbeddingBatch, Options, ScoreKind, TopicAlgorithm},
    analysis_result::Result as AnalysisResult,
};
use std::collections::BTreeMap;

#[derive(Debug)]
pub(in super::super) enum Failure {
    Work(Error),
    Semantic(semantic::Error),
    Lexical(super::Failure),
    Empty,
}
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Work(error)
    }
}
impl From<semantic::Error> for Failure {
    fn from(error: semantic::Error) -> Self {
        Self::Semantic(error)
    }
}

/// Batch ingress and canonical authorization remain with the service caller.
pub(in super::super) fn lexical(
    prepared: Prepared,
    options: Options,
    batch: Option<&EmbeddingBatch>,
    run: Run,
    work: &Work<'_>,
) -> Result<AnalysisResult, Failure> {
    work.check()?;
    if options.action != Action::Topics
        || options.controls.focus.is_none()
        || !options.controls.categories.is_empty()
        || matches!(options.controls.topic_algorithm, TopicAlgorithm::Bertopic)
    {
        return Err(Error::Invalid("focused lexical topics require NMF or LDA focus").into());
    }
    // The released runtime refuses the original empty selection before asking
    // for embeddings, but a focus that excludes all rows is a valid result.
    if prepared.units.is_empty() {
        return Err(Failure::Empty);
    }
    let fingerprint = metadata::fingerprint(&prepared.units, work)?;
    let mut baseline = metadata::admit(&prepared, &options, &run, work)?;
    if let Some(batch) = batch {
        baseline = baseline
            .checked_add(semantic::batch_bytes(batch, work)?)
            .ok_or(Error::Budget)?;
        // The borrowed Batch stays alive beside its copied result metadata.
        for value in [&batch.recipe, &batch.model, &batch.device] {
            baseline = baseline.checked_add(value.len()).ok_or(Error::Budget)?;
        }
    }
    work.allocation(baseline)?;
    let semantic::Inputs {
        prepared,
        vectors,
        guidance,
        excluded,
    } = semantic::inputs(prepared, &options, batch, work)?;
    // Original metadata admission reserves every source member, including those
    // moved into excluded. Texts are moved into fit, never cloned. Normalization
    // and guidance matrices no longer coexist with lexical fit buffers.
    drop((vectors, guidance));
    let context = Context {
        fingerprint,
        excluded,
        batch,
    };
    if prepared.units.is_empty() {
        return empty(prepared, options, run, context);
    }
    fit_prepared(prepared, options, run, context, baseline, work).map_err(Failure::Lexical)
}

fn empty(
    mut prepared: Prepared,
    options: Options,
    run: Run,
    context: Context<'_>,
) -> Result<AnalysisResult, Failure> {
    let method = match options.controls.topic_algorithm {
        TopicAlgorithm::Nmf => "nmf",
        TopicAlgorithm::Lda => "lda",
        TopicAlgorithm::Bertopic => return Err(Error::Invalid("not a lexical algorithm").into()),
    };
    let mut provenance = metadata::provenance(
        &mut prepared,
        options,
        run,
        format!("mash-rust-topic-v1;{method};no-fit;focus-excluded-all"),
        context.fingerprint,
    );
    provenance.software.remove("nalgebra");
    metadata::embedding(&mut provenance, context.batch);
    prepared.coverage.analysed_units = 0;
    prepared.coverage.unusable_units = 0;
    prepared.coverage.unclassified_units = 0;
    prepared
        .warnings
        .push("No selected chats meet the semantic focus threshold.".to_owned());
    Ok(AnalysisResult::Topics {
        format_version: 1,
        run_id: provenance.run_id.clone(),
        unit: prepared.unit,
        text: prepared.text,
        topics: Vec::new(),
        units: Vec::new(),
        topic_weights: BTreeMap::new(),
        coverage: prepared.coverage,
        provenance,
        warnings: prepared.warnings,
        charts: BTreeMap::new(),
        phases: None,
        score_kind: ScoreKind::Mixture,
        unclassified: Vec::new(),
        focus_excluded: context.excluded,
        preparation_changes: prepared.preparation_changes,
        acknowledgement_excluded: prepared
            .acknowledgement_excluded
            .into_iter()
            .map(metadata::member)
            .collect(),
    })
}

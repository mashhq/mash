//! Supplied categories retain overlapping signed similarities and source evidence.
mod bounds;
mod summaries;
#[cfg(test)]
mod tests;

use super::{Run, metadata};
use crate::insights::analysis::{
    prepare::Prepared,
    semantic,
    topics::{Error, Work},
};
use mash_protocol::insights::{
    analysis::{Action, EmbeddingBatch, Options, ScoreKind},
    analysis_result::Result as AnalysisResult,
};
use std::collections::BTreeMap;

pub(in super::super) const ALGORITHM: &str =
    "mash-rust-semantic-v1;cosine-normalized;category-centroid-v1;equal-description-examples";

#[derive(Debug)]
pub(in super::super) enum Failure {
    Work(Error),
    Semantic(semantic::Error),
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
type Result<T> = std::result::Result<T, Failure>;

/// Canonical authorization and Batch ingress are owned by the service caller.
/// Like lexical fitting, this returns the actual shared result before rendering.
pub(in super::super) fn supplied(
    prepared: Prepared,
    options: Options,
    batch: &EmbeddingBatch,
    run: Run,
    work: &Work<'_>,
) -> Result<AnalysisResult> {
    work.check()?;
    if options.action != Action::Topics || options.controls.categories.is_empty() {
        return Err(Error::Invalid("supplied topics require categories").into());
    }
    if prepared.units.is_empty() {
        return Err(Failure::Empty);
    }
    // Fingerprint/provenance describe the original selection, before focus.
    let fingerprint = metadata::fingerprint(&prepared.units, work)?;
    let baseline = bounds::admit(&prepared, &options, batch, &run, work)?;
    let inputs = semantic::inputs(prepared, &options, Some(batch), work)?;
    let centers = semantic::category_vectors(&options, &inputs.guidance, work)?;
    let scores = semantic::category_scores(&inputs, &centers, work)?;
    let semantic::Inputs {
        mut prepared,
        excluded,
        vectors,
        guidance,
    } = inputs;
    // Semantic's own phase admission includes normalization/guidance; release
    // those real buffers before vocabulary uses the remaining live allowance.
    drop((centers, vectors, guidance));
    let summaries::Summaries {
        topics,
        weights,
        classified,
    } = summaries::build(&prepared.units, &options, &scores, baseline, work)?;
    let members: Vec<_> = std::mem::take(&mut prepared.units)
        .into_iter()
        .map(metadata::member)
        .collect();
    let unclassified: Vec<_> = members
        .iter()
        .zip(classified)
        .filter(|(_, matched)| !matched)
        .map(|(member, _)| member.clone())
        .collect();
    prepared.coverage.analysed_units = u64::try_from(members.len()).map_err(|_| Error::Budget)?;
    prepared.coverage.unusable_units = 0;
    prepared.coverage.unclassified_units =
        u64::try_from(unclassified.len()).map_err(|_| Error::Budget)?;
    let mut provenance = metadata::provenance(
        &mut prepared,
        options,
        run,
        ALGORITHM.to_owned(),
        fingerprint,
    );
    // No factor model ran; never infer numerical software from the request's
    // otherwise irrelevant lexical algorithm selection.
    provenance.software.remove("nalgebra");
    provenance.embedding_recipe = Some(batch.recipe.clone());
    provenance.embedding_model = Some(batch.model.clone());
    provenance.device.clone_from(&batch.device);
    prepared.warnings.push(
        "Category scores are cosine similarities. A chat may match several categories.".to_owned(),
    );
    Ok(AnalysisResult::Topics {
        format_version: 1,
        run_id: provenance.run_id.clone(),
        unit: prepared.unit,
        text: prepared.text,
        topics,
        units: members,
        topic_weights: weights,
        coverage: prepared.coverage,
        provenance,
        warnings: prepared.warnings,
        charts: BTreeMap::new(),
        phases: None,
        score_kind: ScoreKind::CosineSimilarity,
        unclassified,
        focus_excluded: excluded,
        preparation_changes: prepared.preparation_changes,
        acknowledgement_excluded: prepared
            .acknowledgement_excluded
            .into_iter()
            .map(metadata::member)
            .collect(),
    })
}

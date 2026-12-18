//! Genuine normalized clustering and PCA coordinates, before presentation.
mod bounds;
mod finish;
mod grouping;
mod summaries;
#[cfg(test)]
mod tests;

pub(super) use super::topics_result::Run;
use super::{
    prepare::Prepared,
    projection, semantic,
    topics::{Error, Work},
    topics_result::metadata,
};
use mash_protocol::insights::{
    analysis::{Action, ClusterAlgorithm, EmbeddingBatch, Options, ProjectionMethod},
    analysis_result::Result as AnalysisResult,
};

#[derive(Debug)]
pub(super) enum Failure {
    Work(Error),
    Semantic(semantic::Error),
    EmbeddingsRequired,
    Empty,
    Unsupported,
    GroupCount { maximum: usize },
    TooManyGroups,
    ClusterSize,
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

/// Authorization, installed-model ingress, final charts and transport remain
/// with the service caller. Unsupported algorithms retain the genuine Python
/// path until their actual numerical replacements exist.
pub(super) fn fit(
    prepared: Prepared,
    options: Options,
    batch: Option<&EmbeddingBatch>,
    run: Run,
    work: &Work<'_>,
) -> Result<AnalysisResult> {
    work.check()?;
    if options.action != Action::Clusters {
        return Err(Error::Invalid("cluster fitting requires a clusters request").into());
    }
    mash_protocol::insights::analysis::validation::validate(&options)
        .map_err(|_| Error::Invalid("invalid cluster request"))?;
    // The original cluster API checks these in the opposite order from topics.
    let batch = batch.ok_or(Failure::EmbeddingsRequired)?;
    if prepared.units.is_empty() {
        return Err(Failure::Empty);
    }
    if options.controls.projection != ProjectionMethod::Pca
        || options.controls.cluster_algorithm == ClusterAlgorithm::Semantic
    {
        return Err(Failure::Unsupported);
    }
    let baseline = bounds::admit(&prepared, &options, batch, &run, work)?;
    let fingerprint = metadata::fingerprint(&prepared.units, work)?;
    let semantic::Inputs {
        mut prepared,
        vectors,
        guidance,
        excluded,
    } = semantic::inputs(prepared, &options, Some(batch), work)?;
    // No categories are accepted here. Focus is already applied; do not retain
    // its normalized guidance while numerical fitting and labels allocate.
    drop(guidance);
    let nested = bounds::remaining(baseline, work)?;
    let grouped = grouping::fit(&vectors, &options, &nested)?;
    let retained = bounds::numeric(baseline, &vectors, grouped.labels.capacity(), work)?;
    let projection_work = bounds::remaining(retained - vectors.values.capacity() * 8, work)?;
    let (coordinates, projection) = projection::pca(&vectors, options.seed, &projection_work)?;
    let retained = retained
        .checked_add(
            coordinates
                .values
                .capacity()
                .checked_mul(8)
                .ok_or(Error::Budget)?,
        )
        .ok_or(Error::Budget)?;
    let summary_work = bounds::remaining(retained, work)?;
    let (clusters, order) = summaries::build(
        &mut prepared.units,
        &vectors,
        &grouped.labels,
        &grouped.algorithm,
        &options,
        &summary_work,
    )?;
    finish::build(
        finish::Fitted {
            prepared,
            grouped,
            coordinates,
            projection,
            clusters,
            order,
            fingerprint,
            excluded,
        },
        options,
        batch,
        run,
        work,
    )
}

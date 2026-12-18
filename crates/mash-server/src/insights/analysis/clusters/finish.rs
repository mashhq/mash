//! Move measured groups and coordinates into the actual shared result.
use super::{
    AnalysisResult, EmbeddingBatch, Error, Options, Prepared, Result, Run, Work, grouping,
    metadata, projection,
};
use crate::insights::analysis::topics::matrix::Dense;
use mash_protocol::insights::analysis::{Cluster, FocusExcluded, Operation, Projection};
use std::collections::BTreeMap;

pub(super) struct Fitted {
    pub prepared: Prepared,
    pub grouped: grouping::Grouped,
    pub coordinates: Dense,
    pub projection: Projection,
    pub clusters: Vec<Cluster>,
    pub order: Vec<usize>,
    pub fingerprint: String,
    pub excluded: Vec<FocusExcluded>,
}

pub(super) fn build(
    fit: Fitted,
    options: Options,
    batch: &EmbeddingBatch,
    run: Run,
    work: &Work<'_>,
) -> Result<AnalysisResult> {
    let Fitted {
        mut prepared,
        grouped,
        coordinates,
        projection,
        clusters,
        order,
        fingerprint,
        excluded,
    } = fit;
    let mut membership = Vec::new();
    membership
        .try_reserve_exact(prepared.units.len())
        .map_err(|_| Error::Budget)?;
    for (row, unit) in std::mem::take(&mut prepared.units).into_iter().enumerate() {
        work.check()?;
        let mut member = metadata::member(unit);
        member.cluster_id = grouped.labels[row].map(|label| format!("group-{}", label + 1));
        member.ungrouped_reason = grouped.labels[row]
            .is_none()
            .then_some(mash_protocol::insights::analysis::UngroupedReason::DensityNoise);
        member.x = Some(coordinates.row(row)[0]);
        member.y = Some(coordinates.row(row)[1]);
        membership.push((member, order[row]));
    }
    membership.sort_by(|(left, left_rank), (right, right_rank)| {
        left.cluster_id
            .as_deref()
            .unwrap_or("")
            .cmp(right.cluster_id.as_deref().unwrap_or(""))
            .then(left_rank.cmp(right_rank))
    });
    work.check()?;
    prepared.coverage.analysed_units =
        u64::try_from(membership.len()).map_err(|_| Error::Budget)?;
    prepared.coverage.unusable_units = 0;
    prepared.warnings.push(if grouped.fixed {
        "Fixed group counts partition every usable unit.".to_owned()
    } else {
        "Automatic grouping may leave distinct conversations ungrouped.".to_owned()
    });
    if membership.is_empty() {
        prepared
            .warnings
            .push("No selected chats meet the semantic focus threshold.".to_owned());
    }
    let algorithm = format!(
        "{};projection=pca;{};labels=grouped-tfidf-sublinear-unicode-1-2gram-20000-english-conversational-v1-stopwords",
        grouped.algorithm,
        projection::RECIPE
    );
    let mut provenance = metadata::provenance(&mut prepared, options, run, algorithm, fingerprint);
    provenance.operation = Operation::Clusters;
    provenance.software.remove("nalgebra");
    if projection.fitted {
        provenance
            .software
            .insert("nalgebra".to_owned(), "0.35.0".to_owned());
    }
    provenance.embedding_recipe = Some(batch.recipe.clone());
    provenance.embedding_model = Some(batch.model.clone());
    provenance.device.clone_from(&batch.device);
    work.check()?;
    Ok(AnalysisResult::Clusters {
        format_version: 1,
        run_id: provenance.run_id.clone(),
        unit: provenance.request.unit,
        text: provenance.request.text,
        clusters,
        ungrouped_count: u64::try_from(
            grouped
                .labels
                .iter()
                .filter(|label| label.is_none())
                .count(),
        )
        .map_err(|_| Error::Budget)?,
        membership: membership.into_iter().map(|(member, _)| member).collect(),
        coverage: prepared.coverage,
        provenance,
        warnings: prepared.warnings,
        charts: BTreeMap::new(),
        projection,
        focus_excluded: excluded,
        preparation_changes: prepared.preparation_changes,
        acknowledgement_excluded: prepared
            .acknowledgement_excluded
            .into_iter()
            .map(metadata::member)
            .collect(),
    })
}

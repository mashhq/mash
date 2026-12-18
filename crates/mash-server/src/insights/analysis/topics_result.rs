//! Actual lexical fit to source-linked topics; presentation is applied afterwards.
pub(super) mod categories;
#[cfg(test)]
pub(super) mod focused;
mod metadata;
mod summaries;
#[cfg(test)]
mod tests;
use super::{
    prepare::Prepared,
    topics::{
        Error, Work,
        discover::{self, DiscoverError, Fitted},
    },
};
use mash_protocol::insights::{
    analysis::{Action, EmbeddingBatch, FocusExcluded, GroupCount, Options, ScoreKind},
    analysis_result::Result as AnalysisResult,
};
use std::collections::BTreeMap;

pub(super) struct Run {
    pub executed_at: String,
    pub id: String,
}

#[derive(Debug)]
pub(super) enum Failure {
    Work(Error),
    Fit(DiscoverError),
    Empty,
    AutomaticCount,
    Semantic,
}
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Work(error)
    }
}
impl From<DiscoverError> for Failure {
    fn from(error: DiscoverError) -> Self {
        Self::Fit(error)
    }
}
type Result<T> = std::result::Result<T, Failure>;

/// Original selection identity and semantic evidence survive the focused fit.
struct Context<'a> {
    fingerprint: String,
    excluded: Vec<FocusExcluded>,
    batch: Option<&'a EmbeddingBatch>,
}

pub(super) fn lexical(
    prepared: Prepared,
    options: Options,
    run: Run,
    work: &Work<'_>,
) -> Result<AnalysisResult> {
    work.check()?;
    if options.action != Action::Topics {
        return Err(Error::Invalid("topic fitting requires a topics request").into());
    }
    if options.controls.focus.is_some() || !options.controls.categories.is_empty() {
        return Err(Failure::Semantic);
    }
    if prepared.units.is_empty() {
        return Err(Failure::Empty);
    }
    if !matches!(options.topic_count, GroupCount::Fixed(_)) {
        return Err(Failure::AutomaticCount);
    }
    let baseline = metadata::admit(&prepared, &options, &run, work)?;
    let context = Context {
        fingerprint: metadata::fingerprint(&prepared.units, work)?,
        excluded: Vec::new(),
        batch: None,
    };
    fit_prepared(prepared, options, run, context, baseline, work)
}

fn fit_prepared(
    mut prepared: Prepared,
    options: Options,
    run: Run,
    context: Context<'_>,
    baseline: usize,
    work: &Work<'_>,
) -> Result<AnalysisResult> {
    let GroupCount::Fixed(count) = options.topic_count else {
        return Err(Failure::AutomaticCount);
    };
    // Fit and display inspect every prepared text, including zero-vocabulary
    // rows. Move strings rather than copying the bounded dialogue corpus.
    let contents: Vec<_> = prepared
        .units
        .iter_mut()
        .map(|unit| std::mem::take(&mut unit.content))
        .collect();
    let fit_work = Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work.max_bytes.checked_sub(baseline).ok_or(Error::Budget)?,
    };
    let fitted = discover::fit(
        &contents,
        options.controls.topic_algorithm,
        usize::try_from(count).map_err(|_| Error::Budget)?,
        options.seed,
        &fit_work,
    )?;
    assemble(
        prepared, &contents, options, run, context, &fitted, baseline, work,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the consumed preparation, genuine fit and their admitted footprint remain explicit"
)]
fn assemble(
    mut prepared: Prepared,
    contents: &[String],
    options: Options,
    run: Run,
    context: Context<'_>,
    fitted: &Fitted,
    baseline: usize,
    work: &Work<'_>,
) -> Result<AnalysisResult> {
    metadata::fitted(fitted, contents, baseline, work)?;
    summaries::validate(fitted, &options, prepared.units.len())?;
    let original_count = prepared.units.len();
    let mut selected = fitted.row_indices.iter().copied().peekable();
    let units: Vec<_> = std::mem::take(&mut prepared.units)
        .into_iter()
        .enumerate()
        .filter_map(|(row, unit)| {
            if selected.peek() == Some(&row) {
                selected.next();
                Some(unit)
            } else {
                None
            }
        })
        .collect();
    let summaries::Summaries {
        topics,
        topic_weights,
        classified,
        algorithm,
        notices,
    } = summaries::build(&units, contents, &options, fitted, work)?;
    let mut warnings = std::mem::take(&mut prepared.warnings);
    warnings.extend(notices);
    let members: Vec<_> = units.into_iter().map(metadata::member).collect();
    let unclassified: Vec<_> = members
        .iter()
        .zip(classified)
        .filter(|(_, yes)| !yes)
        .map(|(member, _)| member.clone())
        .collect();
    prepared.coverage.analysed_units = u64::try_from(members.len()).map_err(|_| Error::Budget)?;
    prepared.coverage.unusable_units =
        u64::try_from(original_count - members.len()).map_err(|_| Error::Budget)?;
    prepared.coverage.unclassified_units =
        u64::try_from(unclassified.len()).map_err(|_| Error::Budget)?;
    let mut provenance =
        metadata::provenance(&mut prepared, options, run, algorithm, context.fingerprint);
    metadata::embedding(&mut provenance, context.batch);
    Ok(AnalysisResult::Topics {
        format_version: 1,
        run_id: provenance.run_id.clone(),
        unit: prepared.unit,
        text: prepared.text,
        topics,
        units: members,
        topic_weights,
        coverage: prepared.coverage,
        provenance,
        warnings,
        charts: BTreeMap::new(),
        phases: None,
        score_kind: ScoreKind::Mixture,
        unclassified,
        focus_excluded: context.excluded,
        preparation_changes: prepared.preparation_changes,
        acknowledgement_excluded: prepared
            .acknowledgement_excluded
            .into_iter()
            .map(metadata::member)
            .collect(),
    })
}

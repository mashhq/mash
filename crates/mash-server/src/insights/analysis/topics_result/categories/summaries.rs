//! Stable selected-row evidence, genuine sparse TFIDF weighting and display terms.
use super::{BTreeMap, Error, Options, Result, Work, bounds};
use crate::insights::analysis::{
    qualification, terms,
    topics::{matrix::Dense, vocabulary},
};
use mash_protocol::insights::analysis::{
    LabelMethod, PreparedUnit, QualificationStatus, TermBasis, Topic,
};

pub(super) struct Summaries {
    pub topics: Vec<Topic>,
    pub weights: BTreeMap<String, Vec<f64>>,
    pub classified: Vec<bool>,
}

pub(super) fn build(
    units: &[PreparedUnit],
    options: &Options,
    scores: &Dense,
    mut baseline: usize,
    work: &Work<'_>,
) -> Result<Summaries> {
    if scores.rows != units.len() || scores.columns != options.controls.categories.len() {
        return Err(Error::Invalid("category score dimensions differ").into());
    }
    let mut result = Summaries {
        topics: Vec::new(),
        weights: BTreeMap::new(),
        classified: vec![false; units.len()],
    };
    for (column, category) in options.controls.categories.iter().enumerate() {
        work.check()?;
        let nested = bounds::remaining(baseline, work)?;
        let weights: Vec<_> = (0..units.len())
            .map(|row| scores.row(row)[column])
            .collect();
        let support = qualification::prepared(
            units,
            &weights,
            &options.controls.qualification,
            Some(options.controls.category_threshold),
            &nested,
        )?;
        let mut selected: Vec<_> = (0..units.len())
            .filter(|row| weights[*row] > 0.0 && weights[*row] >= support.threshold)
            .collect();
        selected.sort_by(|left, right| weights[*right].total_cmp(&weights[*left]));
        let representatives = selected
            .iter()
            .take(3)
            .map(|row| units[*row].reference.clone())
            .collect();
        let (keywords, measured) = display(units, &weights, &selected, options, &nested)?;
        if matches!(support.status, QualificationStatus::Qualified) {
            for row in &selected {
                result.classified[*row] = true;
            }
        }
        let topic = Topic {
            id: category.id.clone(),
            label: category.name.clone(),
            label_method: LabelMethod::Supplied,
            keywords,
            terms: measured,
            term_basis: TermBasis::Model,
            weighted_units: None,
            matched_units: Some(u64::try_from(selected.len()).map_err(|_| Error::Budget)?),
            representative_units: representatives,
            qualification: Some(support),
            signature: Some(format!("category:{}", category.id)),
        };
        // Each earlier category's display strings stay live during the next
        // vectorization. Charge their owned capacities, not only final JSON.
        let retained = topic
            .keywords
            .iter()
            .map(String::capacity)
            .chain(topic.terms.iter().map(|term| term.term.capacity()))
            .try_fold(4096usize, |total, length| {
                total.checked_add(length).ok_or(Error::Budget)
            })?;
        baseline = baseline.checked_add(retained).ok_or(Error::Budget)?;
        work.allocation(baseline)?;
        result.weights.insert(topic.id.clone(), weights);
        result.topics.push(topic);
    }
    Ok(result)
}

fn display(
    units: &[PreparedUnit],
    weights: &[f64],
    selected: &[usize],
    options: &Options,
    work: &Work<'_>,
) -> Result<(
    Vec<String>,
    Vec<mash_protocol::insights::analysis::TopicTerm>,
)> {
    if selected.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let contents: Vec<_> = selected
        .iter()
        .map(|row| units[*row].content.clone())
        .collect();
    let vocabulary = match vocabulary::with_limits(&contents, false, 1, 1.0, work) {
        Ok(vocabulary) => vocabulary,
        Err(Error::Invalid("no_vocabulary")) => return Ok((Vec::new(), Vec::new())),
        Err(error) => return Err(error.into()),
    };
    // SciPy CSR transpose-vector multiplication adds source rows in order.
    // Keep actual sparse storage and never invent a dense fitted factor model.
    let mut bytes = contents.iter().try_fold(0usize, |total, value| {
        total.checked_add(value.capacity()).ok_or(Error::Budget)
    })?;
    for capacity in [
        vocabulary.matrix.values.capacity(),
        vocabulary.matrix.indices.capacity(),
        vocabulary.matrix.offsets.capacity(),
        vocabulary.words.len(),
    ] {
        bytes = capacity
            .checked_mul(8)
            .and_then(|value| bytes.checked_add(value))
            .ok_or(Error::Budget)?;
    }
    for word in &vocabulary.words {
        bytes = bytes.checked_add(word.capacity()).ok_or(Error::Budget)?;
    }
    bytes = vocabulary
        .words
        .capacity()
        .checked_mul(size_of::<String>())
        .and_then(|headers| bytes.checked_add(headers))
        .and_then(|headers| headers.checked_add(vocabulary.usable.capacity()))
        .ok_or(Error::Budget)?;
    let nested = bounds::remaining(bytes, work)?;
    let mut components = vec![0.0; vocabulary.words.len()];
    for (row, selected_row) in selected.iter().enumerate() {
        work.check()?;
        for (column, value) in vocabulary.matrix.row(row) {
            components[column] += value * weights[*selected_row];
        }
    }
    Ok(terms::terms(
        &components,
        &vocabulary.words,
        &contents,
        &options.controls,
        &nested,
    )?)
}

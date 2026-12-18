//! Stable topic display order and source-qualified evidence from the genuine fit.
use super::super::{qualification, terms, topics::matrix::Dense};
use super::{Error, Fitted, Work, metadata};
use mash_protocol::insights::analysis::{
    LabelMethod, Options, PreparedUnit, QualificationStatus, TermBasis, Topic, TopicAlgorithm,
};
use std::collections::BTreeMap;

pub(super) struct Summaries {
    pub topics: Vec<Topic>,
    pub topic_weights: BTreeMap<String, Vec<f64>>,
    pub classified: Vec<bool>,
    pub algorithm: String,
    pub notices: Vec<String>,
}

pub(super) fn validate(fit: &Fitted, options: &Options, units: usize) -> Result<(), Error> {
    let valid_iterations = match options.controls.topic_algorithm {
        TopicAlgorithm::Nmf => (1..=500).contains(&fit.iterations),
        TopicAlgorithm::Lda => fit.iterations == 50,
        TopicAlgorithm::Bertopic => false,
    };
    if !valid_iterations
        || fit.weights.rows != fit.row_indices.len()
        || fit.weights.columns != fit.components.rows
        || fit.evidence.rows != fit.row_indices.len()
        || fit.evidence.columns != fit.components.rows
        || fit.row_indices.iter().any(|row| *row >= units)
        || fit.row_indices.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(Error::Invalid("fitted topic evidence dimensions differ"));
    }
    Ok(())
}

pub(super) fn build(
    units: &[PreparedUnit],
    contents: &[String],
    options: &Options,
    fit: &Fitted,
    work: &Work<'_>,
) -> Result<Summaries, Error> {
    let broad = terms::broad_topics(&fit.weights, work)?;
    let mut order: Vec<_> = (0..fit.components.rows).collect();
    order.sort_by_key(|column| (broad[*column], *column));
    let values = order
        .iter()
        .flat_map(|column| fit.components.row(*column).iter().copied())
        .collect();
    let components = Dense::new(order.len(), fit.words.len(), values, work)?;
    let labels =
        terms::distinctive_labels(&components, &fit.words, contents, &options.controls, work)?;
    let algorithm = format!(
        "{};{};distinctive-labels-v1;broad-last-2.5x-v1",
        fit.engine, fit.recipe
    );
    let mut result = Summaries {
        topics: Vec::new(),
        topic_weights: BTreeMap::new(),
        classified: vec![false; units.len()],
        algorithm,
        notices: metadata::notices(fit, &broad, options, work)?,
    };
    for (index, column) in order.into_iter().enumerate() {
        work.check()?;
        let weights: Vec<_> = (0..units.len())
            .map(|row| fit.weights.row(row)[column])
            .collect();
        let support =
            qualification::prepared(units, &weights, &options.controls.qualification, None, work)?;
        let (keywords, measured) = terms::terms(
            components.row(index),
            &fit.words,
            contents,
            &options.controls,
            work,
        )?;
        let mut ranked: Vec<_> = (0..units.len()).collect();
        ranked.sort_by(|left, right| {
            fit.evidence.row(*right)[column].total_cmp(&fit.evidence.row(*left)[column])
        });
        work.check()?;
        let representatives = ranked
            .into_iter()
            .filter(|row| weights[*row] > 0.0 && weights[*row] >= support.threshold)
            .take(3)
            .map(|row| units[row].reference.clone())
            .collect();
        let signature = qualification::signature(
            &result.algorithm,
            units.iter().map(|unit| &unit.reference),
            &weights,
            work,
        )?;
        if matches!(support.status, QualificationStatus::Qualified) {
            for (row, weight) in weights.iter().enumerate() {
                if row % 256 == 0 {
                    work.check()?;
                }
                result.classified[row] |= *weight > 0.0 && *weight >= support.threshold;
            }
        }
        let id = format!("topic-{}", index + 1);
        result.topics.push(Topic {
            id: id.clone(),
            label: if broad[column] {
                format!("Broad: {}", labels[index])
            } else {
                labels[index].clone()
            },
            label_method: LabelMethod::Keywords,
            keywords,
            terms: measured,
            term_basis: TermBasis::Model,
            weighted_units: Some(terms::sum_values(&weights, work)?),
            matched_units: None,
            signature: Some(signature),
            qualification: Some(support),
            representative_units: representatives,
        });
        result.topic_weights.insert(id, weights);
    }
    Ok(result)
}

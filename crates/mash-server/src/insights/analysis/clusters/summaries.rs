//! Group-relative TF-IDF labels and original-space representative evidence.
use super::{Error, Options, Result, Work};
use crate::insights::analysis::{
    qualification, terms,
    topics::{matrix::Dense, vocabulary},
};
use mash_protocol::insights::analysis::{Cluster, LabelMethod, PreparedUnit};

type Groups = Vec<(usize, Vec<usize>)>;

pub(super) fn build(
    units: &mut [PreparedUnit],
    vectors: &Dense,
    labels: &[Option<usize>],
    algorithm: &str,
    options: &Options,
    work: &Work<'_>,
) -> Result<(Vec<Cluster>, Vec<usize>)> {
    if labels.len() != units.len() || vectors.rows != units.len() {
        return Err(Error::Invalid("cluster result rows differ").into());
    }
    let rows = units.len();
    let baseline = rows
        .checked_mul(128)
        .and_then(|bytes| bytes.checked_add(vectors.columns.checked_mul(64)?))
        .ok_or(Error::Budget)?;
    work.allocation(baseline)?;
    let groups = groups(labels, work)?;
    let display = keywords(units, &groups, options, baseline, work)?;
    let mut order = Vec::new();
    order.try_reserve_exact(rows).map_err(|_| Error::Budget)?;
    order.extend(0..rows);
    let mut summaries = Vec::new();
    summaries
        .try_reserve_exact(groups.len())
        .map_err(|_| Error::Budget)?;
    let mut center = Vec::new();
    center
        .try_reserve_exact(vectors.columns)
        .map_err(|_| Error::Budget)?;
    center.resize(vectors.columns, 0.0);
    let mut weights = Vec::new();
    weights.try_reserve_exact(rows).map_err(|_| Error::Budget)?;
    let mut distances = Vec::new();
    distances
        .try_reserve_exact(rows)
        .map_err(|_| Error::Budget)?;
    for ((label, indices), words) in groups.iter().zip(display) {
        work.check()?;
        let ranked = representatives(vectors, indices, &mut center, &mut distances, work)?;
        for (rank, &(row, _)) in ranked.iter().enumerate() {
            order[row] = rank;
        }
        weights.clear();
        weights.resize(indices.len(), 1.0);
        let signature = qualification::signature(
            algorithm,
            indices.iter().map(|row| &units[*row].reference),
            &weights,
            work,
        )?;
        summaries.push(Cluster {
            id: format!("group-{}", label + 1),
            label: if words.is_empty() {
                format!("Group {}", label + 1)
            } else {
                words
                    .iter()
                    .take(3)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" · ")
            },
            label_method: LabelMethod::Keywords,
            keywords: words,
            unit_count: u64::try_from(indices.len()).map_err(|_| Error::Budget)?,
            representative_units: ranked
                .iter()
                .take(3)
                .map(|(row, _)| units[*row].reference.clone())
                .collect(),
            signature: Some(signature),
        });
    }
    Ok((summaries, order))
}

fn groups(labels: &[Option<usize>], work: &Work<'_>) -> Result<Groups> {
    let mut values = Vec::new();
    values.try_reserve_exact(50).map_err(|_| Error::Budget)?;
    for label in labels.iter().flatten() {
        work.check()?;
        if !values.contains(label) {
            values.push(*label);
        }
        if values.len() > 50 {
            return Err(super::Failure::TooManyGroups);
        }
    }
    values.sort_unstable();
    let mut groups = Vec::new();
    groups
        .try_reserve_exact(values.len())
        .map_err(|_| Error::Budget)?;
    for label in values {
        let count = labels.iter().filter(|value| **value == Some(label)).count();
        let mut selected = Vec::new();
        selected
            .try_reserve_exact(count)
            .map_err(|_| Error::Budget)?;
        for (row, value) in labels.iter().enumerate() {
            if row % 256 == 0 {
                work.check()?;
            }
            if *value == Some(label) {
                selected.push(row);
            }
        }
        groups.push((label, selected));
    }
    Ok(groups)
}

fn keywords(
    units: &mut [PreparedUnit],
    groups: &Groups,
    options: &Options,
    mut baseline: usize,
    work: &Work<'_>,
) -> Result<Vec<Vec<String>>> {
    if groups.is_empty() {
        return Ok(Vec::new());
    }
    let grouped = joined(units, groups, work)?;
    let vocabulary = match vocabulary::with_limits(&grouped, false, 1, 1.0, work) {
        Ok(vocabulary) => vocabulary,
        Err(Error::Invalid("no_vocabulary")) => return Ok(vec![Vec::new(); groups.len()]),
        Err(error) => return Err(error.into()),
    };
    for capacity in [
        vocabulary.matrix.values.capacity(),
        vocabulary.matrix.indices.capacity(),
        vocabulary.matrix.offsets.capacity(),
        vocabulary.words.capacity() * 3,
    ] {
        baseline = baseline
            .checked_add(capacity.checked_mul(8).ok_or(Error::Budget)?)
            .ok_or(Error::Budget)?;
    }
    for word in &vocabulary.words {
        baseline = baseline.checked_add(word.capacity()).ok_or(Error::Budget)?;
    }
    baseline = baseline
        .checked_add(vocabulary.words.len().checked_mul(8).ok_or(Error::Budget)?)
        .ok_or(Error::Budget)?;
    let mut result = Vec::new();
    result
        .try_reserve_exact(groups.len())
        .map_err(|_| Error::Budget)?;
    let mut scores = Vec::new();
    scores
        .try_reserve_exact(vocabulary.words.len())
        .map_err(|_| Error::Budget)?;
    scores.resize(vocabulary.words.len(), 0.0);
    for (row, (_, indices)) in groups.iter().enumerate() {
        work.check()?;
        scores.fill(0.0);
        for (column, weight) in vocabulary.matrix.row(row) {
            scores[column] = weight;
        }
        // Move each original text briefly; display path matching sees the
        // original document boundaries, without cloning the dialogue corpus.
        let mut contents = Vec::new();
        contents
            .try_reserve_exact(indices.len())
            .map_err(|_| Error::Budget)?;
        for index in indices {
            contents.push(std::mem::take(&mut units[*index].content));
        }
        let nested = super::bounds::remaining(baseline, work)?;
        let ranked = terms::ranked_terms(
            &scores,
            &vocabulary.words,
            &contents,
            &options.controls,
            6,
            &nested,
        );
        for (index, content) in indices.iter().zip(contents) {
            units[*index].content = content;
        }
        let ranked = ranked?;
        let mut bytes = 0usize;
        for &index in &ranked {
            bytes = bytes
                .checked_add(vocabulary.words[index].len())
                .ok_or(Error::Budget)?;
        }
        baseline = baseline
            .checked_add(bytes.checked_mul(2).ok_or(Error::Budget)?)
            .ok_or(Error::Budget)?;
        work.allocation(baseline)?;
        result.push(
            ranked
                .into_iter()
                .map(|index| vocabulary.words[index].clone())
                .collect(),
        );
    }
    Ok(result)
}

fn representatives(
    vectors: &Dense,
    indices: &[usize],
    center: &mut [f64],
    distances: &mut Vec<f64>,
    work: &Work<'_>,
) -> Result<Vec<(usize, f64)>> {
    center.fill(0.0);
    for &row in indices {
        work.check()?;
        for (column, target) in center.iter_mut().enumerate() {
            if column % 256 == 0 {
                work.check()?;
            }
            *target += vectors.row(row)[column];
        }
    }
    if vectors.columns == 1 {
        distances.clear();
        for &row in indices {
            distances.push(vectors.row(row)[0]);
        }
        center[0] = terms::sum_values(distances, work)?;
    }
    let count = f64::from(u32::try_from(indices.len()).map_err(|_| Error::Budget)?);
    for coordinate in center.iter_mut() {
        *coordinate /= count;
    }
    distances.clear();
    let mut ranked = Vec::new();
    ranked
        .try_reserve_exact(indices.len())
        .map_err(|_| Error::Budget)?;
    for &row in indices {
        work.check()?;
        let mut distance = 0.0;
        for (column, (value, mean)) in vectors.row(row).iter().zip(center.iter()).enumerate() {
            if column % 256 == 0 {
                work.check()?;
            }
            distance += (value - mean) * (value - mean);
        }
        if !distance.is_finite() {
            return Err(Error::Invalid("nonfinite representative distance").into());
        }
        ranked.push((row, distance.sqrt()));
    }
    ranked.sort_by(|left, right| left.1.total_cmp(&right.1));
    work.check()?;
    Ok(ranked)
}

fn joined(units: &[PreparedUnit], groups: &Groups, work: &Work<'_>) -> Result<Vec<String>> {
    let mut grouped = Vec::new();
    grouped
        .try_reserve_exact(groups.len())
        .map_err(|_| Error::Budget)?;
    for (_, indices) in groups {
        let count = indices
            .iter()
            .try_fold(0usize, |total, row| {
                total
                    .checked_add(units[*row].content.len())
                    .ok_or(Error::Budget)
            })?
            .checked_add(indices.len().saturating_sub(1))
            .ok_or(Error::Budget)?;
        let mut content = String::new();
        content
            .try_reserve_exact(count)
            .map_err(|_| Error::Budget)?;
        for (index, row) in indices.iter().enumerate() {
            work.check()?;
            if index != 0 {
                content.push('\n');
            }
            content.push_str(&units[*row].content);
        }
        grouped.push(content);
    }
    Ok(grouped)
}

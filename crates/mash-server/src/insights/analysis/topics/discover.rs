//! Lexical discovery's numerical closure; presentation and qualification live above it.
//! Adapted sklearn cosine semantics; retained notices: `../THIRD_PARTY_NOTICES.txt`.
//! Versioned numerical fixture contract: `tests/README.md`.
use super::{
    Error, Work, lda,
    matrix::{Csr, Dense},
    nmf, support, vocabulary,
};
use mash_protocol::insights::analysis::TopicAlgorithm;

#[derive(Debug, PartialEq, Eq)]
pub(in super::super) enum DiscoverError {
    Numerical(Error),
    TopicCount { maximum: usize },
    EmptyComponents,
    UnsupportedAlgorithm,
}
impl From<Error> for DiscoverError {
    fn from(error: Error) -> Self {
        Self::Numerical(error)
    }
}
type Result<T> = std::result::Result<T, DiscoverError>;

#[derive(Debug)]
pub(in super::super) struct Fitted {
    pub row_indices: Vec<usize>,
    pub words: Vec<String>,
    pub weights: Dense,
    pub components: Dense,
    pub evidence: Dense,
    pub iterations: usize,
    pub engine: &'static str,
    pub recipe: String,
    pub nmf_iteration_limit: bool,
}

pub(in super::super) fn fit(
    contents: &[String],
    algorithm: TopicAlgorithm,
    count: usize,
    seed: u32,
    work: &Work<'_>,
) -> Result<Fitted> {
    work.check()?;
    let counts = match algorithm {
        TopicAlgorithm::Nmf => false,
        TopicAlgorithm::Lda => true,
        TopicAlgorithm::Bertopic => return Err(DiscoverError::UnsupportedAlgorithm),
    };
    let vocabulary::Vocabulary {
        matrix,
        words,
        usable,
    } = vocabulary::build(contents, counts, work)?;
    let rows = usable.iter().filter(|keep| **keep).count();
    let maximum = rows.min(words.len()).min(50);
    if count == 0 || count > maximum {
        return Err(DiscoverError::TopicCount { maximum });
    }
    let common = lexical_bytes(contents, &words)?;
    let matrix_bytes = csr_bytes(&matrix)?;
    // Both sparse copies coexist only while removing zero-vocabulary rows.
    work.allocation(
        common
            .checked_add(matrix_bytes.checked_mul(2).ok_or(Error::Budget)?)
            .ok_or(Error::Budget)?,
    )?;
    let matrix = if rows == matrix.rows {
        matrix
    } else {
        matrix.retained(&usable, work)?
    };
    let mut row_indices = Vec::new();
    row_indices
        .try_reserve_exact(rows)
        .map_err(|_| Error::Budget)?;
    row_indices.extend(
        usable
            .iter()
            .enumerate()
            .filter_map(|(row, keep)| keep.then_some(row)),
    );
    drop(usable);
    let baseline = common
        .checked_add(csr_bytes(&matrix)?)
        .ok_or(Error::Budget)?;
    // Existing kernels admit their live workspace; reserve the immutable corpus
    // and lexical metadata first so their allowances cannot spend the same bytes.
    let kernel_work = Work {
        deadline: work.deadline,
        cancelled: work.cancelled,
        max_bytes: work.max_bytes.checked_sub(baseline).ok_or(Error::Budget)?,
    };
    let (weights, components, iterations) = if counts {
        let fit = lda::initialized(&matrix, count, seed, &kernel_work)?;
        (fit.weights, fit.components, fit.iterations)
    } else {
        let fit = nmf::initialized(&matrix, count, seed, &kernel_work)?;
        (fit.weights, fit.components, fit.iterations)
    };
    let (row_indices, weights, evidence) = finish(
        &matrix,
        row_indices,
        weights,
        &components,
        counts,
        baseline,
        work,
    )?;
    let recipe = recipe(counts, contents.len());
    Ok(Fitted {
        row_indices,
        words,
        weights,
        components,
        evidence,
        iterations,
        engine: "mash-rust-topic-v1",
        recipe,
        nmf_iteration_limit: !counts && iterations == 500,
    })
}

fn lexical_bytes(contents: &[String], words: &[String]) -> super::Result<usize> {
    let text_bytes = contents.iter().try_fold(0usize, |n, text| {
        n.checked_add(text.capacity()).ok_or(Error::Budget)
    })?;
    let word_bytes = words.iter().try_fold(0usize, |n, word| {
        n.checked_add(word.capacity()).ok_or(Error::Budget)
    })?;
    // Include input String headers, row IDs/masks, lexical metadata and bounded
    // recipe/container headers in addition to the actual live string capacities.
    text_bytes
        .checked_add(word_bytes)
        .and_then(|n| n.checked_add(words.len().checked_mul(size_of::<String>())?))
        .and_then(|n| n.checked_add(contents.len().checked_mul(size_of::<String>() + 16)?))
        .and_then(|n| n.checked_add(1024))
        .ok_or(Error::Budget)
}

fn recipe(counts: bool, input_rows: usize) -> String {
    let min_df = if input_rows >= 20 { "2" } else { "1" };
    let max_df = if input_rows >= 10 { "0.5" } else { "1" };
    let features = if counts {
        "count"
    } else {
        "tfidf-sublinear-l2"
    };
    let method = if counts {
        "lda-batch-vb50-as103-mt19937-v1"
    } else {
        "nmf-randomized-lu-nalgebra0.35.0-nndsvda-cd500-v1;nmf-zero-baseline-eps-v1"
    };
    format!(
        "{features}-ucd15-nfkd-unicode-1-2gram-20000-english-conversational-v1-stopwords-mindf{min_df}-maxdf{max_df};feature-frequency-lexical-ties-v1;{method};row-normalized"
    )
}

fn csr_bytes(matrix: &Csr) -> super::Result<usize> {
    matrix
        .offsets
        .len()
        .checked_add(matrix.indices.len())
        .and_then(|n| n.checked_add(matrix.values.len()))
        .and_then(|n| n.checked_mul(8))
        .ok_or(Error::Budget)
}

pub(super) fn finish(
    matrix: &Csr,
    mut rows: Vec<usize>,
    mut weights: Dense,
    components: &Dense,
    counts: bool,
    baseline: usize,
    work: &Work<'_>,
) -> Result<(Vec<usize>, Dense, Dense)> {
    work.check()?;
    let k = components.rows;
    if k == 0
        || rows.len() != matrix.rows
        || weights.rows != matrix.rows
        || weights.columns != k
        || components.columns != matrix.columns
        || weights.values.len() != matrix.rows.checked_mul(k).ok_or(Error::Budget)?
        || components.values.len() != k.checked_mul(matrix.columns).ok_or(Error::Budget)?
        || weights
            .values
            .iter()
            .chain(&components.values)
            .any(|value| !value.is_finite() || *value < 0.0)
    {
        return Err(Error::Invalid("invalid fitted topic dimensions or values").into());
    }
    for row in 0..k {
        work.check()?;
        let total: f64 = components.row(row).iter().sum();
        if !total.is_finite() {
            return Err(Error::Invalid("nonfinite component total").into());
        }
        if total == 0.0 {
            return Err(DiscoverError::EmptyComponents);
        }
    }
    // Reserve all simultaneously live factors, support transpose/Gram, evidence,
    // row sums/masks and cosine scales before beginning derived allocations.
    let extra = matrix
        .rows
        .checked_mul(k)
        .and_then(|n| n.checked_mul(2))
        .and_then(|n| n.checked_add(matrix.columns.checked_mul(k)?.checked_mul(2)?))
        .and_then(|n| n.checked_add(k.checked_mul(k)?))
        .and_then(|n| n.checked_add(matrix.rows.checked_mul(3)?))
        .and_then(|n| n.checked_add(k.checked_mul(2)?))
        .and_then(|n| n.checked_mul(8))
        .ok_or(Error::Budget)?;
    work.allocation(baseline.checked_add(extra).ok_or(Error::Budget)?)?;
    let supported = if counts {
        None
    } else {
        Some(support::supported(matrix, &weights, components, work)?)
    };
    let mut modeled = Vec::new();
    modeled
        .try_reserve_exact(matrix.rows)
        .map_err(|_| Error::Budget)?;
    let mut retained = 0;
    for row in 0..matrix.rows {
        if row % 128 == 0 {
            work.check()?;
        }
        let values = &mut weights.values[row * k..(row + 1) * k];
        let total: f64 = values.iter().sum();
        if !total.is_finite() {
            return Err(Error::Invalid("nonfinite mixture total").into());
        }
        let keep = !counts || total > 0.0;
        modeled.push(keep);
        if !keep {
            continue;
        }
        if supported.as_ref().map_or(total > 0.0, |mask| mask[row]) {
            for value in values {
                *value /= total;
            }
        } else {
            values.fill(0.0);
        }
        weights
            .values
            .copy_within(row * k..(row + 1) * k, retained * k);
        rows[retained] = rows[row];
        retained += 1;
    }
    weights.rows = retained;
    weights.values.truncate(retained * k);
    rows.truncate(retained);
    let evidence = cosine(matrix, components, &modeled, work)?;
    Ok((rows, weights, evidence))
}

pub(super) fn cosine(
    matrix: &Csr,
    components: &Dense,
    modeled: &[bool],
    work: &Work<'_>,
) -> super::Result<Dense> {
    let k = components.rows;
    let mut scales = Dense::zeros(1, k, work)?;
    for (topic, scale) in scales.values.iter_mut().enumerate() {
        work.check()?;
        let norm = components
            .row(topic)
            .iter()
            .map(|value| value * value)
            .sum::<f64>()
            .sqrt();
        if !norm.is_finite() {
            return Err(Error::Invalid("nonfinite cosine component norm"));
        }
        // sklearn's dense normalize treats scales below ten eps as one.
        *scale = if norm < 10.0 * f64::EPSILON {
            1.0
        } else {
            norm
        };
    }
    let mut result = Dense::zeros(modeled.iter().filter(|keep| **keep).count(), k, work)?;
    let mut output = 0;
    for (row, keep) in modeled.iter().enumerate() {
        if row % 128 == 0 {
            work.check()?;
        }
        if !keep {
            continue;
        }
        let norm = matrix
            .row(row)
            .map(|(_, value)| value * value)
            .sum::<f64>()
            .sqrt();
        if !norm.is_finite() {
            return Err(Error::Invalid("nonfinite cosine row norm"));
        }
        // Sparse normalize leaves zero-norm rows unchanged (including underflow).
        let scale = if norm == 0.0 { 1.0 } else { norm };
        for (position, (column, value)) in matrix.row(row).enumerate() {
            if position % 1024 == 0 {
                work.check()?;
            }
            for topic in 0..k {
                result.values[output * k + topic] += (value / scale)
                    * (components.values[topic * matrix.columns + column] / scales.values[topic]);
            }
        }
        output += 1;
    }
    if result
        .values
        .iter()
        .any(|value| !value.is_finite() || *value < 0.0)
    {
        return Err(Error::Invalid("nonfinite cosine evidence"));
    }
    Ok(result)
}

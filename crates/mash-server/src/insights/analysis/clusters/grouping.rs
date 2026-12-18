//! Actual fixed and normalized-density policy, independently of display maps.
use super::{Error, Failure, Options, Result, Work};
use crate::insights::analysis::{density, kmeans, topics::matrix::Dense};
use mash_protocol::insights::analysis::GroupCount;

pub(super) struct Grouped {
    pub labels: Vec<Option<usize>>,
    pub algorithm: String,
    pub fixed: bool,
}

pub(super) fn fit(vectors: &Dense, options: &Options, work: &Work<'_>) -> Result<Grouped> {
    work.check()?;
    // The extra row-aligned labels coexist briefly with the kernel's output.
    work.allocation(
        vectors
            .values
            .capacity()
            .checked_mul(8)
            .and_then(|bytes| bytes.checked_add(vectors.rows.checked_mul(256)?))
            .ok_or(Error::Budget)?,
    )?;
    match options.group_count {
        GroupCount::Fixed(count) => {
            let count = usize::try_from(count).map_err(|_| Error::Budget)?;
            let distinct = distinct(vectors, work)?;
            if vectors.rows != 0 && count > distinct {
                return Err(Failure::GroupCount {
                    maximum: distinct.min(50),
                });
            }
            let mut labels = Vec::new();
            if vectors.rows != 0 {
                let fit = kmeans::fit(vectors, count, options.seed, work)?;
                if !fit.inertia.is_finite() || fit.iterations == 0 {
                    return Err(Error::Invalid("invalid completed KMeans fit").into());
                }
                drop(fit.centers);
                labels
                    .try_reserve_exact(vectors.rows)
                    .map_err(|_| Error::Budget)?;
                for label in fit.labels {
                    labels.push(Some(label));
                }
            }
            Ok(Grouped {
                labels,
                algorithm: format!("{};input=normalized", kmeans::RECIPE),
                fixed: true,
            })
        }
        GroupCount::Automatic(_) => {
            let minimum = options
                .controls
                .min_cluster_size
                .map_or(vectors.rows.clamp(2, 5), |value| value as usize);
            let samples = options
                .controls
                .min_samples
                .map_or(minimum, |value| value as usize);
            if vectors.rows != 0
                && ((options.controls.min_cluster_size.is_some() && minimum > vectors.rows)
                    || (options.controls.min_samples.is_some() && samples > vectors.rows))
            {
                return Err(Failure::ClusterSize);
            }
            let labels = if vectors.rows >= 2 {
                density::fit(vectors, minimum, samples, work)?.labels
            } else {
                vec![None; vectors.rows]
            };
            let mut occupied = std::collections::BTreeSet::new();
            for label in labels.iter().flatten() {
                work.check()?;
                occupied.insert(*label);
            }
            if occupied.len() > 50 {
                return Err(Failure::TooManyGroups);
            }
            Ok(Grouped {
                labels,
                algorithm: format!(
                    "{};input=normalized;min_cluster_size={minimum};min_samples={samples}",
                    density::RECIPE
                ),
                fixed: false,
            })
        }
    }
}

#[expect(
    clippy::float_cmp,
    reason = "np.unique uses exact finite row equality and identifies signed zeros"
)]
fn distinct(vectors: &Dense, work: &Work<'_>) -> Result<usize> {
    use std::hash::{DefaultHasher, Hasher};
    let mut rows = Vec::new();
    rows.try_reserve_exact(vectors.rows)
        .map_err(|_| Error::Budget)?;
    for row in 0..vectors.rows {
        work.check()?;
        let mut hash = DefaultHasher::new();
        for (column, value) in vectors.row(row).iter().enumerate() {
            if column % 256 == 0 {
                work.check()?;
            }
            // np.unique identifies signed zeros; no tolerance merges near rows.
            hash.write_u64(if *value == 0.0 { 0 } else { value.to_bits() });
        }
        rows.push((hash.finish(), row));
    }
    // Sort only fixed-width integer keys. Expensive row comparisons below are
    // explicitly polled and confirm equality after every possible hash collision.
    rows.sort_unstable();
    work.check()?;
    let mut count = 0;
    let mut previous_hash = None;
    let mut representatives = Vec::new();
    representatives
        .try_reserve_exact(vectors.rows)
        .map_err(|_| Error::Budget)?;
    for (hash, row) in rows {
        work.check()?;
        if previous_hash != Some(hash) {
            representatives.clear();
        }
        let mut equal = false;
        for &old in &representatives {
            let mut same = true;
            for (column, (left, right)) in vectors.row(row).iter().zip(vectors.row(old)).enumerate()
            {
                if column % 256 == 0 {
                    work.check()?;
                }
                if left != right {
                    same = false;
                    break;
                }
            }
            if same {
                equal = true;
                break;
            }
        }
        if !equal {
            count += 1;
            representatives.push(row);
        }
        previous_hash = Some(hash);
    }
    Ok(count)
}

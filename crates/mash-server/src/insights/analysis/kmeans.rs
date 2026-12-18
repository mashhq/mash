//! Bounded Euclidean greedy-kmeans++ / Lloyd kernel; not yet a runtime caller.
//! Algorithm: sklearn 1.9.1 `_kmeans.py` and `_k_means_{lloyd,common}.pyx`.
//! See `../THIRD_PARTY_NOTICES.txt` and `kmeans/REFERENCE.md` for source and limits.
mod initialize;
mod lloyd;
#[cfg(test)]
mod tests;
mod workspace;

use super::topics::{Error, Result, Work, matrix::Dense, random::RandomState};
use workspace::Workspace;

pub(super) const RECIPE: &str =
    "mash-rust-kmeans-v1;greedy-kmeans++;mt19937;lloyd;init10;max_iter300;tol1e-4";

#[derive(Debug)]
pub(super) struct Fitted {
    pub labels: Vec<usize>,
    pub centers: Dense,
    pub inertia: f64,
    pub iterations: usize,
}

#[derive(Clone, Copy)]
struct Settings {
    runs: usize,
    max_iter: usize,
    tolerance: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            runs: 10,
            max_iter: 300,
            tolerance: 1e-4,
        }
    }
}

pub(super) fn fit(input: &Dense, clusters: usize, seed: u32, work: &Work<'_>) -> Result<Fitted> {
    fitted(input, clusters, seed, Settings::default(), None, work)
}

fn fitted(
    input: &Dense,
    clusters: usize,
    seed: u32,
    settings: Settings,
    initial: Option<&Dense>,
    work: &Work<'_>,
) -> Result<Fitted> {
    let mut state = Workspace::new(input, clusters, work)?;
    let tolerance = state.prepare(input, settings.tolerance, work)?;
    let mut random = RandomState::new(seed);
    let mut best = None;
    for _ in 0..settings.runs {
        work.check()?;
        state.initialize(initial, &mut random, work)?;
        let run = lloyd::run(&mut state, settings.max_iter, tolerance, work)?;
        let chosen = match best {
            None => true,
            Some((inertia, _)) => {
                run.0 < inertia
                    && !same_partition(&state.labels, &state.best_labels, &mut state.mapping, work)?
            }
        };
        if chosen {
            state.best_labels.copy_from_slice(&state.labels);
            state.best.values.copy_from_slice(&state.centers.values);
            best = Some(run);
        }
    }
    let (inertia, iterations) = best.ok_or(Error::Invalid("KMeans requires an initialization"))?;
    for cluster in 0..clusters {
        poll(cluster, work)?;
        for column in 0..input.columns {
            poll(column, work)?;
            let value = &mut state.best.values[cluster * input.columns + column];
            *value += state.mean[column];
            finite(*value)?;
        }
    }
    work.check()?;
    Ok(Fitted {
        labels: state.best_labels,
        centers: state.best,
        inertia,
        iterations,
    })
}

/// A bijection, including when a fit has fewer occupied centers than requested.
fn same_partition(
    left: &[usize],
    right: &[usize],
    mapping: &mut [usize],
    work: &Work<'_>,
) -> Result<bool> {
    mapping.fill(usize::MAX);
    let (forward, backward) = mapping.split_at_mut(mapping.len() / 2);
    for (row, (&left, &right)) in left.iter().zip(right).enumerate() {
        poll(row, work)?;
        if (forward[left] != usize::MAX && forward[left] != right)
            || (backward[right] != usize::MAX && backward[right] != left)
        {
            return Ok(false);
        }
        forward[left] = right;
        backward[right] = left;
    }
    Ok(true)
}

fn poll(index: usize, work: &Work<'_>) -> Result<()> {
    if index.is_multiple_of(256) {
        work.check()?;
    }
    Ok(())
}

fn finite(value: f64) -> Result<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(Error::Invalid("nonfinite KMeans arithmetic"))
    }
}

fn zeros<T: Clone + Default>(count: usize) -> Result<Vec<T>> {
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| Error::Budget)?;
    values.resize(count, T::default());
    Ok(values)
}

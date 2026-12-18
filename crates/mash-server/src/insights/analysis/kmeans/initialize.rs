//! Greedy k-means++ with the shared integer-seeded `NumPy` `RandomState` stream.
use super::{Dense, RandomState, Result, Work, finite, poll, workspace::Workspace};

pub(super) fn dot(left: &[f64], right: &[f64], work: &Work<'_>) -> Result<f64> {
    let mut total = 0.0;
    for (column, (left, right)) in left.iter().zip(right).enumerate() {
        poll(column, work)?;
        total += left * right;
    }
    finite(total)
}

fn distance(
    input: &Dense,
    norms: &[f64],
    left: usize,
    right: usize,
    work: &Work<'_>,
) -> Result<f64> {
    // Same expression order as sklearn.metrics.pairwise._euclidean_distances.
    let product = dot(input.row(left), input.row(right), work)?;
    Ok(finite((-2.0 * product + norms[left]) + norms[right])?.max(0.0))
}

pub(super) fn seed(state: &mut Workspace, random: &mut RandomState, work: &Work<'_>) -> Result<()> {
    let rows = state.input.rows;
    let n = f64::from(u32::try_from(rows).map_err(|_| super::Error::Budget)?);
    // Explicit probabilities take RandomState.choice's CDF/uniform path. Its
    // CDF is normalized again by its sequentially accumulated final element.
    let mut cdf = 0.0;
    for (row, value) in state.closest.iter_mut().enumerate() {
        poll(row, work)?;
        cdf += 1.0 / n;
        *value = cdf;
    }
    let draw = random.uniform();
    let mut first = rows - 1;
    for (row, value) in state.closest.iter().enumerate() {
        poll(row, work)?;
        if draw < value / cdf {
            first = row;
            break;
        }
    }
    state.indices[0] = first;
    let d = state.input.columns;
    state.centers.values[..d].copy_from_slice(state.input.row(first));
    let mut potential = 0.0;
    for row in 0..rows {
        poll(row, work)?;
        let value = distance(&state.input, &state.norms, first, row, work)?;
        state.closest[row] = value;
        potential += value;
    }
    for cluster in 1..state.centers.rows {
        work.check()?;
        // Consume every trial draw before evaluating candidates.
        for candidate in &mut state.candidates {
            let target = random.uniform() * potential;
            let mut cumulative = 0.0;
            *candidate = rows - 1;
            for (row, value) in state.closest.iter().enumerate() {
                poll(row, work)?;
                cumulative += value;
                if cumulative >= target {
                    *candidate = row;
                    break;
                }
            }
        }
        let mut best = f64::INFINITY;
        let mut selected = 0;
        for &candidate in &state.candidates {
            let mut candidate_potential = 0.0;
            for row in 0..rows {
                poll(row, work)?;
                let value = distance(&state.input, &state.norms, candidate, row, work)?
                    .min(state.closest[row]);
                state.candidate[row] = value;
                candidate_potential += value;
            }
            finite(candidate_potential)?;
            if candidate_potential < best {
                best = candidate_potential;
                selected = candidate;
                state.best_candidate.copy_from_slice(&state.candidate);
            }
        }
        potential = best;
        state.closest.copy_from_slice(&state.best_candidate);
        state.indices[cluster] = selected;
        state.centers.values[cluster * d..(cluster + 1) * d]
            .copy_from_slice(state.input.row(selected));
    }
    Ok(())
}

//! Dense Lloyd assignment, farthest-point relocation and convergence.
use super::{Error, Result, Work, finite, initialize::dot, poll, workspace::Workspace};
use crate::insights::analysis::terms::sum_values;

pub(super) fn run(
    state: &mut Workspace,
    max_iter: usize,
    tolerance: f64,
    work: &Work<'_>,
) -> Result<(f64, usize)> {
    if max_iter == 0 {
        return Err(Error::Invalid("KMeans requires an iteration"));
    }
    state.labels.fill(usize::MAX);
    state.previous.fill(usize::MAX);
    let mut iterations = 0;
    let mut strict = false;
    for _ in 0..max_iter {
        work.check()?;
        assign(state, true, work)?;
        relocate(state, work)?;
        average(state, work)?;
        for cluster in 0..state.centers.rows {
            poll(cluster, work)?;
            let shift = squared(state.centers.row(cluster), state.next.row(cluster), work)?.sqrt();
            state.shifts[cluster] = shift * shift;
        }
        std::mem::swap(&mut state.centers, &mut state.next);
        iterations += 1;
        strict = state.labels == state.previous;
        if strict || sum_values(&state.shifts, work)? <= tolerance {
            break;
        }
        state.previous.copy_from_slice(&state.labels);
    }
    if !strict {
        assign(state, false, work)?;
    }
    let mut inertia = 0.0;
    for row in 0..state.input.rows {
        poll(row, work)?;
        inertia += squared(
            state.input.row(row),
            state.centers.row(state.labels[row]),
            work,
        )?;
    }
    Ok((finite(inertia)?, iterations))
}

fn assign(state: &mut Workspace, update: bool, work: &Work<'_>) -> Result<()> {
    state.next.values.fill(0.0);
    state.weights.fill(0.0);
    for cluster in 0..state.centers.rows {
        poll(cluster, work)?;
        state.shifts[cluster] = dot(state.centers.row(cluster), state.centers.row(cluster), work)?;
    }
    for row in 0..state.input.rows {
        poll(row, work)?;
        let mut best = f64::INFINITY;
        let mut label = 0;
        for cluster in 0..state.centers.rows {
            poll(cluster, work)?;
            let distance = finite(
                state.shifts[cluster]
                    - 2.0 * dot(state.input.row(row), state.centers.row(cluster), work)?,
            )?;
            if distance < best {
                best = distance;
                label = cluster;
            }
        }
        state.labels[row] = label;
        if update {
            state.weights[label] += 1.0;
            for column in 0..state.input.columns {
                poll(column, work)?;
                state.next.values[label * state.input.columns + column] +=
                    state.input.row(row)[column];
            }
        }
    }
    Ok(())
}

pub(super) fn relocate(state: &mut Workspace, work: &Work<'_>) -> Result<()> {
    if !state.weights.contains(&0.0) {
        return Ok(());
    }
    let mut maximum = 0.0_f64;
    for row in 0..state.input.rows {
        poll(row, work)?;
        let distance = squared(
            state.input.row(row),
            state.centers.row(state.labels[row]),
            work,
        )?;
        state.distances[row] = distance;
        maximum = maximum.max(distance);
    }
    if maximum == 0.0 {
        return Ok(());
    }
    state.relocated.fill(false);
    let mut empty = 0;
    for cluster in 0..state.centers.rows {
        poll(cluster, work)?;
        if state.weights[cluster] == 0.0 {
            state.indices[empty] = cluster;
            empty += 1;
        }
    }
    for index in 0..empty {
        work.check()?;
        let cluster = state.indices[index];
        // Stable v1 policy: descending distance, greatest row index on ties.
        // NumPy's argpartition tail is unsorted; v1 makes order explicit.
        let mut farthest = None;
        for row in 0..state.input.rows {
            poll(row, work)?;
            if !state.relocated[row]
                && farthest.is_none_or(|old| state.distances[row] >= state.distances[old])
            {
                farthest = Some(row);
            }
        }
        let row = farthest.ok_or(Error::Invalid("KMeans relocation exhausted rows"))?;
        state.relocated[row] = true;
        let old = state.labels[row];
        for column in 0..state.input.columns {
            poll(column, work)?;
            let value = state.input.row(row)[column];
            state.next.values[old * state.input.columns + column] -= value;
            state.next.values[cluster * state.input.columns + column] = value;
        }
        state.weights[cluster] = 1.0;
        state.weights[old] -= 1.0;
    }
    Ok(())
}

fn average(state: &mut Workspace, work: &Work<'_>) -> Result<()> {
    let mut largest = 0;
    for cluster in 0..state.centers.rows {
        poll(cluster, work)?;
        if state.weights[cluster] > state.weights[largest] {
            largest = cluster;
        }
    }
    for cluster in 0..state.centers.rows {
        poll(cluster, work)?;
        let weight = state.weights[cluster];
        for column in 0..state.input.columns {
            poll(column, work)?;
            let index = cluster * state.input.columns + column;
            state.next.values[index] = if weight > 0.0 {
                finite(state.next.values[index] * (1.0 / weight))?
            } else {
                state.next.values[largest * state.input.columns + column]
            };
        }
    }
    Ok(())
}

/// Cython's four-feature unrolling, with the remaining coordinates after it.
fn squared(left: &[f64], right: &[f64], work: &Work<'_>) -> Result<f64> {
    let mut total = 0.0;
    let blocks = left.len() / 4 * 4;
    for column in (0..blocks).step_by(4) {
        poll(column, work)?;
        let a = left[column] - right[column];
        let b = left[column + 1] - right[column + 1];
        let c = left[column + 2] - right[column + 2];
        let d = left[column + 3] - right[column + 3];
        total += ((a * a + b * b) + c * c) + d * d;
    }
    for column in blocks..left.len() {
        poll(column, work)?;
        let delta = left[column] - right[column];
        total += delta * delta;
    }
    finite(total)
}

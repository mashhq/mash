//! Self-inclusive core distances and an implicit mutual-reachability Prim MST.
//! Adapted from sklearn1.9.1 _linkage.pyx; see shared retained notices.
use super::*;

#[derive(Debug, Clone, Copy)]
pub(super) struct Edge {
    pub left: usize,
    pub right: usize,
    pub distance: f64,
}

pub(super) fn distance(left: &[f64], right: &[f64], work: &Work<'_>) -> Result<f64> {
    let mut squared = 0.0;
    for (index, (left, right)) in left.iter().zip(right).enumerate() {
        if index % 1024 == 0 {
            work.check()?;
        }
        let difference = left - right;
        squared += difference * difference;
    }
    let value = squared.sqrt();
    if !value.is_finite() {
        return Err(Error::Invalid("Euclidean density distance overflow"));
    }
    Ok(value)
}

pub(super) fn core(data: &Dense, samples: usize, work: &Work<'_>) -> Result<Vec<f64>> {
    let mut result = vec![0.0; data.rows];
    let mut scratch = vec![0.0; data.rows];
    for (row, value) in result.iter_mut().enumerate() {
        work.check()?;
        for (other, target) in scratch.iter_mut().enumerate() {
            *target = distance(data.row(row), data.row(other), work)?;
        }
        // The zero self-distance counts as one neighbor, including duplicates.
        *value = *scratch
            .select_nth_unstable_by(samples - 1, f64::total_cmp)
            .1;
        work.check()?;
    }
    Ok(result)
}

pub(super) fn mst(data: &Dense, core: &[f64], work: &Work<'_>) -> Result<Vec<Edge>> {
    let mut edges = Vec::with_capacity(data.rows - 1);
    let mut in_tree = vec![false; data.rows];
    let mut minimum = vec![f64::INFINITY; data.rows];
    let mut sources = vec![1; data.rows];
    let mut current = 0;
    for _ in 0..data.rows - 1 {
        work.check()?;
        in_tree[current] = true;
        let mut next = None;
        let mut shortest = f64::MAX;
        for other in 0..data.rows {
            if in_tree[other] {
                continue;
            }
            let previous = minimum[other];
            let previous_source = sources[other];
            let reach = core[current].max(core[other]).max(distance(
                data.row(current),
                data.row(other),
                work,
            )?);
            if reach < previous {
                minimum[other] = reach;
                sources[other] = current;
                if reach < shortest {
                    shortest = reach;
                    next = Some((current, other));
                }
            } else if previous < shortest {
                shortest = previous;
                next = Some((previous_source, other));
            }
        }
        let (source, target) = next.ok_or(Error::Invalid("density MST is disconnected"))?;
        edges.push(Edge {
            left: source,
            right: target,
            distance: shortest,
        });
        current = target;
    }
    Ok(edges)
}

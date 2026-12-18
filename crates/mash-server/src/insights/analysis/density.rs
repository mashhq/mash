//! Genuine Euclidean HDBSCAN, with explicit Rust-v1 stable edge ties.
//! Source pointers and retained BSD notices are in `THIRD_PARTY_NOTICES.txt`.
mod graph;
mod select;
#[cfg(test)]
mod tests;
mod tree;

use super::topics::{Error, Result, Work, matrix::Dense};

pub(super) const RECIPE: &str = "mash-rust-density-v1;euclidean;self-inclusive-core;prim;stable-discovery-edge-ties;condensed-eom;root-excluded";

#[derive(Debug)]
pub(super) struct Fit {
    /// Original row order; None is genuine density noise, never missing data.
    pub labels: Vec<Option<usize>>,
}

/// Input is already authorized and, where required, normalized by the caller.
/// Reduced coordinates must not be normalized here. Wrapper no-fit policies,
/// source identity, 50-group caps and presentation remain outside this kernel.
pub(super) fn fit(data: &Dense, minimum: usize, samples: usize, work: &Work<'_>) -> Result<Fit> {
    admit(data, minimum, samples, work)?;
    let core = graph::core(data, samples, work)?;
    let mut mst = graph::mst(data, &core, work)?;
    // Rust v1 deliberately preserves Prim discovery order for equal weights.
    // NumPy's default argsort is not a portable stable tie contract.
    mst.sort_by(|left, right| left.distance.total_cmp(&right.distance));
    work.check()?;
    let hierarchy = tree::linkage(&mst, data.rows, work)?;
    let condensed = tree::condense(&hierarchy, data.rows, minimum, work)?;
    let labels = select::labels(&condensed, data.rows, work)?;
    Ok(Fit { labels })
}

fn admit(data: &Dense, minimum: usize, samples: usize, work: &Work<'_>) -> Result<()> {
    work.check()?;
    if !(2..=100_000).contains(&data.rows)
        || !(1..=65_536).contains(&data.columns)
        || !(2..=100_000).contains(&minimum)
        || !(1..=data.rows).contains(&samples)
        || data.rows.checked_mul(data.columns) != Some(data.values.len())
    {
        return Err(Error::Invalid(
            "invalid Euclidean density dimensions or settings",
        ));
    }
    // Charge actual retained input capacity plus conservative simultaneous
    // core/scratch, MST+stable sort, union/linkage/condensed trees, traversals,
    // selection and final labels. No n-by-n distance graph is retained.
    let bytes = data
        .values
        .capacity()
        .checked_mul(size_of::<f64>())
        .and_then(|input| data.rows.checked_mul(2048)?.checked_add(input))
        .and_then(|bytes| bytes.checked_add(65_536))
        .ok_or(Error::Budget)?;
    work.allocation(bytes)?;
    for (index, value) in data.values.iter().enumerate() {
        if index % 4096 == 0 {
            work.check()?;
        }
        if !value.is_finite() {
            return Err(Error::Invalid("density coordinates must be finite"));
        }
    }
    Ok(())
}

//! Stable selected-unit filtering; source evidence is moved, never re-created.
use super::{Dense, Error, FocusExcluded, Guidance, Prepared, Result, Work, math, member};

pub(super) fn apply(
    mut prepared: Prepared,
    vectors: &Dense,
    guidance: &Guidance,
    focus: &mash_protocol::insights::analysis::Focus,
    work: &Work<'_>,
) -> Result<(Prepared, Dense, Vec<FocusExcluded>)> {
    let mut excluded = Vec::new();
    if !focus.min_similarity.is_finite() || !(0.0..=1.0).contains(&focus.min_similarity) {
        return Err(Error::InvalidEmbeddings("invalid focus threshold"));
    }
    let focus_vector = guidance.get("focus")?;
    let mut keep = Vec::new();
    let mut kept = Dense::zeros(vectors.rows, vectors.columns, work)?;
    let mut count = 0;
    for (index, unit) in prepared.units.into_iter().enumerate() {
        work.check()?;
        let score = math::dot(vectors.row(index), focus_vector, work)?.clamp(-1.0, 1.0);
        if score >= focus.min_similarity {
            kept.values[count * kept.columns..(count + 1) * kept.columns]
                .copy_from_slice(vectors.row(index));
            count += 1;
            keep.push(unit);
        } else {
            excluded.push(FocusExcluded {
                member: member(unit),
                similarity: score,
            });
        }
    }
    kept.rows = count;
    kept.values.truncate(count * kept.columns);
    prepared.units = keep;
    prepared.coverage.focus_excluded_units = excluded.len() as u64;
    Ok((prepared, kept, excluded))
}

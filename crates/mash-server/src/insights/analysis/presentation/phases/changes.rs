//! A leader changes only across adjacent observed bins with unambiguous shares.
use super::{
    BTreeMap, BTreeSet, FocusChange, FocusChangeKind, Periods, ProjectPhase, Result,
    TimelineInterval, Work, admit, bounded, observe,
};

pub(super) fn build(
    phases: &[ProjectPhase],
    periods: &Periods,
    interval: &TimelineInterval,
    live: &mut usize,
    work: &Work<'_>,
) -> Result<Vec<FocusChange>> {
    let mut active = BTreeMap::<&str, Vec<(f64, &ProjectPhase)>>::new();
    for phase in phases {
        for item in &phase.activity {
            work.check()?;
            admit(96, live, work)?;
            active
                .entry(&item.period)
                .or_default()
                .push((item.share, phase));
        }
    }
    let mut markers = Vec::new();
    let mut previous: Option<&ProjectPhase> = None;
    let mut previous_end = String::new();
    let mut previous_evidence = BTreeSet::new();
    for (period, observed) in periods {
        work.check()?;
        let start = period.to_string();
        let mut empty = Vec::new();
        let candidates = active.get_mut(start.as_str()).unwrap_or(&mut empty);
        candidates.sort_by(|left, right| right.0.total_cmp(&left.0));
        let tied = candidates.len() >= 2
            && (candidates[0].0 - candidates[1].0).abs()
                <= 1e-9 * candidates[0].0.abs().max(candidates[1].0.abs());
        let current = if tied {
            None
        } else {
            candidates.first().map(|(_, phase)| *phase)
        };
        let evidence: BTreeSet<_> = current.map_or_else(BTreeSet::new, |phase| {
            phase
                .unit_indices
                .iter()
                .copied()
                .filter(|index| observed.contains(index))
                .collect()
        });
        if let (Some(from), Some(to)) = (previous, current)
            && previous_end == start
            && from.topic_id != to.topic_id
        {
            bounded(markers.len() + 1)?;
            admit(
                256 + from.topic_id.len()
                    + to.topic_id.len()
                    + (previous_evidence.len() + evidence.len()).saturating_mul(16),
                live,
                work,
            )?;
            markers.push(FocusChange {
                kind: FocusChangeKind::FocusChange,
                period: start.clone(),
                from_topic_id: from.topic_id.clone(),
                to_topic_id: to.topic_id.clone(),
                unit_indices: previous_evidence.union(&evidence).copied().collect(),
            });
        }
        previous = current;
        previous_end = observe::end(*period, interval)?.to_string();
        previous_evidence = evidence;
    }
    Ok(markers)
}

//! Cross-field checks for dated evidence at the isolated runtime boundary.
use super::super::analysis::{ProjectPhase, ProjectTimeline, Provenance};
use super::Result;
use crate::AppError;
use jiff::civil::Date;
use std::collections::{BTreeMap, HashSet};

fn date(value: &str) -> Option<Date> {
    value.parse().ok()
}

fn range(start: &str, end: &str) -> Option<(Date, Date)> {
    let (start, end) = (date(start)?, date(end)?);
    (start < end).then_some((start, end))
}

fn evidence(indices: &[usize], units: usize) -> bool {
    let mut seen = HashSet::new();
    !indices.is_empty()
        && indices.len() <= units
        && indices
            .iter()
            .all(|index| *index < units && seen.insert(index))
}

fn same_sources(left: &Provenance, right: &Provenance) -> bool {
    left.sources.len() == right.sources.len()
        && left
            .sources
            .iter()
            .zip(&right.sources)
            .all(|(left, right)| {
                left.id == right.id
                    && left.node == right.node
                    && left.revision == right.revision
                    && left.record_revision == right.record_revision
                    && left.schema_version == right.schema_version
                    && std::mem::discriminant(&left.coverage)
                        == std::mem::discriminant(&right.coverage)
            })
}

fn periods(timeline: &ProjectTimeline) -> Option<BTreeMap<Date, (Date, u64)>> {
    let coverage = &timeline.coverage;
    if coverage.dated_units == 0 {
        return (coverage.start.is_none()
            && coverage.end.is_none()
            && timeline.activity.is_empty()
            && timeline.phases.is_empty()
            && timeline.markers.is_empty()
            && timeline.gaps.is_empty())
        .then(BTreeMap::new);
    }
    let bounds = range(coverage.start.as_deref()?, coverage.end.as_deref()?)?;
    let mut periods = BTreeMap::new();
    let mut previous_end = bounds.0;
    for activity in &timeline.activity {
        let (start, end) = range(&activity.period, &activity.end)?;
        if start < previous_end
            || end > bounds.1
            || activity.unit_count == 0
            || activity.unit_count > coverage.dated_units
            || activity.chat_count == 0
            || activity.chat_count > activity.unit_count
        {
            return None;
        }
        periods.insert(start, (end, activity.unit_count));
        previous_end = end;
    }
    (periods.first_key_value()?.0 == &bounds.0 && previous_end == bounds.1).then_some(periods)
}

fn phase_valid(phase: &ProjectPhase, periods: &BTreeMap<Date, (Date, u64)>) -> bool {
    let Some((start, end)) = range(&phase.start, &phase.end) else {
        return false;
    };
    let mut expected = start;
    !phase.activity.is_empty()
        && phase.activity.len() <= 10_000
        && phase.activity.iter().all(|activity| {
            let Some((period, period_end)) = range(&activity.period, &activity.end) else {
                return false;
            };
            let Some((observed_end, observed_count)) = periods.get(&period) else {
                return false;
            };
            let valid = period == expected
                && period_end == *observed_end
                && period_end <= end
                && activity.unit_count > 0
                && activity.unit_count <= *observed_count
                && activity.unit_count <= phase.unit_indices.len() as u64
                && activity.support.is_finite()
                && activity.support >= 0.0
                && activity.share.is_finite()
                && (0.0..=1.0).contains(&activity.share);
            expected = period_end;
            valid
        })
        && expected == end
}

fn gaps_valid(timeline: &ProjectTimeline, periods: &BTreeMap<Date, (Date, u64)>) -> bool {
    let Some((first, _)) = periods.first_key_value() else {
        return timeline.gaps.is_empty();
    };
    let last = periods.last_key_value().map(|(_, (end, _))| end);
    let mut previous_end = *first;
    timeline.gaps.iter().all(|gap| {
        let Some((start, end)) = range(&gap.start, &gap.end) else {
            return false;
        };
        let overlaps = periods
            .range(..end)
            .next_back()
            .is_some_and(|(_, (observed_end, _))| *observed_end > start);
        let valid = start >= previous_end && last.is_some_and(|last| end <= *last) && !overlaps;
        previous_end = end;
        valid
    })
}

impl Result {
    pub fn validate_timeline(&self) -> std::result::Result<(), AppError> {
        let Self::Topics {
            phases: Some(timeline),
            run_id,
            provenance,
            coverage,
            topics,
            units,
            ..
        } = self
        else {
            return Ok(());
        };
        let timeline_coverage = &timeline.coverage;
        let valid = timeline.format_version == 1
            && timeline.run_id == *run_id
            && timeline.provenance.run_id == *run_id
            && provenance.run_id == *run_id
            && timeline.provenance.source_revision == provenance.source_revision
            && same_sources(&timeline.provenance, provenance)
            && timeline.min_share.is_finite()
            && (0.0..=1.0).contains(&timeline.min_share)
            && (1..=100_000).contains(&timeline.min_units)
            && units.len() <= 100_000
            && timeline.phases.len() <= 10_000
            && timeline.activity.len() <= 10_000
            && timeline.markers.len() <= 10_000
            && timeline.gaps.len() <= 10_000
            && timeline_coverage.analysed_units == units.len() as u64
            && timeline.analysis_coverage == *coverage
            && timeline_coverage.analysed_units == coverage.analysed_units
            && timeline_coverage.unknown_time_messages == coverage.unknown_time_messages
            && timeline_coverage.sampled == coverage.sampled
            && timeline_coverage
                .dated_units
                .checked_add(timeline_coverage.undated_units)
                == Some(timeline_coverage.analysed_units);
        let mut phase_ids = HashSet::new();
        let known_topic = |id: &str| topics.iter().any(|topic| topic.id == id);
        let valid = valid
            && periods(timeline).is_some_and(|periods| {
                gaps_valid(timeline, &periods)
                    && timeline.phases.iter().all(|phase| {
                        !phase.id.is_empty()
                            && phase_ids.insert(&phase.id)
                            && !phase.signature.is_empty()
                            && known_topic(&phase.topic_id)
                            && evidence(&phase.unit_indices, units.len())
                            && phase_valid(phase, &periods)
                    })
                    && timeline.markers.iter().all(|marker| {
                        date(&marker.period).is_some_and(|period| periods.contains_key(&period))
                            && known_topic(&marker.from_topic_id)
                            && known_topic(&marker.to_topic_id)
                            && marker.from_topic_id != marker.to_topic_id
                            && evidence(&marker.unit_indices, units.len())
                    })
            });
        if !valid {
            return Err(AppError::usage(
                "invalid project timeline evidence or dates",
            ));
        }
        Ok(())
    }
}

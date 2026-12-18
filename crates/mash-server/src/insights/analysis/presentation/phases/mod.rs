//! Recurring measured phases over observed bins, with source-linked indices.
mod bands;
mod changes;
mod fsum;
mod observe;
mod table;
#[cfg(test)]
mod tests;

use super::{
    AnalysisPresentation, ChartKind, Error, Result, ResultSet, Scalar, ScoreKind, TimelineInterval,
    Topic, View, Work, bounds, calendar, charts, label, timeline, topics,
};
use jiff::civil::Date;
use mash_protocol::insights::analysis::{
    Action, FocusChange, FocusChangeKind, PhaseActivity, ProjectPhase, ProjectTimeline,
    TimelineActivity, TimelineCoverage, TimelineGap, TimelineGapLabel, TimelineKind,
    TimelineOptions,
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_ITEMS: usize = 10_000;
type Periods = BTreeMap<Date, BTreeSet<usize>>;

fn bounded(count: usize) -> Result<()> {
    if count > MAX_ITEMS {
        return Err(Error::TimelineTooLarge);
    }
    Ok(())
}

/// Account retained output growth before copying its rows, strings or indices.
fn admit(additional: usize, live: &mut usize, work: &Work<'_>) -> Result<()> {
    let next = live.checked_add(additional).ok_or(topics::Error::Budget)?;
    work.allocation(next)?;
    *live = next;
    Ok(())
}

fn validate(view: &View<'_>, options: &TimelineOptions, work: &Work<'_>) -> Result<()> {
    options
        .validate(Action::Topics)
        .map_err(|_| Error::Invalid("invalid timeline options"))?;
    if view.units.len() > 100_000 {
        return Err(Error::InvalidTopics("timeline source exceeds 100000 units"));
    }
    let ids: BTreeSet<_> = view.topics.iter().map(|topic| topic.id.as_str()).collect();
    if ids != view.weights.keys().map(String::as_str).collect() {
        return Err(Error::InvalidTopics("topic identities differ from weights"));
    }
    let cosine = matches!(view.score_kind, ScoreKind::CosineSimilarity);
    for weights in view.weights.values() {
        work.check()?;
        if weights.len() != view.units.len() {
            return Err(Error::InvalidTopics(
                "topic weights differ from source units",
            ));
        }
        let minimum = if cosine { -1.0 } else { 0.0 };
        if weights
            .iter()
            .any(|value| !value.is_finite() || !(minimum..=1.0).contains(value))
        {
            return Err(Error::InvalidTopics(
                "topic weights are outside their range",
            ));
        }
    }
    if !cosine {
        for index in 0..view.units.len() {
            if fsum::sum(view.weights.values().map(|weights| weights[index]), work)? > 1.0 + 1e-8 {
                return Err(Error::InvalidTopics("unit topic weights exceed one"));
            }
        }
    }
    Ok(())
}

pub(super) fn build(
    view: &View<'_>,
    options: &TimelineOptions,
    presentation: &AnalysisPresentation,
    retained: usize,
    work: &Work<'_>,
) -> Result<(ProjectTimeline, ResultSet)> {
    validate(view, options, work)?;
    let mut live = view
        .input_bytes
        .saturating_mul(32)
        .saturating_add(retained.saturating_mul(16))
        .saturating_add(bounds::presentation(presentation, work)?.saturating_mul(16));
    work.allocation(live)?;
    let (periods, invalid) = observe::periods(view, options, &mut live, work)?;
    let phases = bands::build(view, &periods, options, presentation, &mut live, work)?;
    let (activity, gaps, dated) =
        observe::activity(view, &periods, &options.interval, &mut live, work)?;
    let markers = changes::build(&phases, &periods, &options.interval, &mut live, work)?;
    let coverage = TimelineCoverage {
        analysed_units: view.units.len() as u64,
        dated_units: dated as u64,
        undated_units: (view.units.len() - dated) as u64,
        unknown_time_messages: view.coverage.unknown_time_messages,
        start: activity.first().map(|item| item.period.clone()),
        end: activity.last().map(|item| item.end.clone()),
        sampled: view.coverage.sampled,
    };
    let zone = view
        .provenance
        .request
        .time_zone
        .as_deref()
        .unwrap_or("UTC");
    let zone_name = if zone == "UTC" {
        "UTC".to_owned()
    } else {
        format!("{zone} time")
    };
    let mut warnings = view.warnings.to_vec();
    warnings.push(format!("Phases describe dated dialogue meeting the selected support thresholds. Boundaries use calendar bins in {zone_name}. Changes mark a different leading theme in adjacent observed bins."));
    warnings.push("Each unit contributes in every period containing selected dialogue. Periods and overlapping themes can count the same unit more than once.".to_owned());
    if coverage.undated_units != 0 || coverage.unknown_time_messages != 0 || invalid != 0 {
        warnings.push("Some dialogue has unknown or unusable dates. Undated units remain in the source evidence and cannot be placed on the timeline.".to_owned());
    }
    if view.coverage.sampled {
        warnings.push("This timeline describes the analysed sample.".to_owned());
    }
    let mut provenance = view.provenance.clone();
    provenance.presentation = presentation.clone();
    let data = ProjectTimeline {
        kind: TimelineKind::ProjectTimeline,
        format_version: 1,
        run_id: view.run_id.to_owned(),
        interval: options.interval.clone(),
        min_share: options.min_share,
        min_units: options.min_units,
        phases,
        markers,
        activity,
        gaps,
        coverage,
        analysis_coverage: view.coverage.clone(),
        warnings,
        provenance,
    };
    let chart = table::build(view, &data, presentation, &mut live, work)?;
    bounds::response(
        &(&data, &chart),
        view.provenance.request.limits.max_response_bytes,
        work,
    )?;
    Ok((data, chart))
}

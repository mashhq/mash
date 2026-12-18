//! Live range endpoints clip only the drawing, never stored phase evidence.
use super::{
    AnalysisPresentation, ChartKind, Date, Error, ProjectPhase, ProjectTimeline, Result, ResultSet,
    Scalar, TimelineInterval, View, Work, admit, calendar, charts, observe, timeline,
};
use jiff::tz::{AmbiguousOffset, TimeZone};

fn midnight(day: Date, zone: &TimeZone) -> Result<i64> {
    let offset = match zone.to_ambiguous_timestamp(day.at(0, 0, 0, 0)).offset() {
        AmbiguousOffset::Unambiguous { offset } => offset,
        AmbiguousOffset::Gap { before, .. } | AmbiguousOffset::Fold { before, .. } => before,
    };
    let days = Date::constant(1970, 1, 1)
        .until(jiff::civil::DateDifference::new(day).largest(jiff::Unit::Day))
        .map_err(|_| Error::Invalid("unusable timeline boundary"))?
        .get_days();
    Ok(i64::from(days) * 86_400_000 - i64::from(offset.seconds()) * 1_000)
}

fn displayed_end(
    view: &View<'_>,
    phase: &ProjectPhase,
    zone: &TimeZone,
    latest: f64,
    work: &Work<'_>,
) -> Result<String> {
    let end: Date = phase
        .end
        .parse()
        .map_err(|_| Error::Invalid("invalid phase end"))?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "legacy timestamp selection uses binary64 milliseconds"
    )]
    let limit = (midnight(end, zone)? as f64).min(latest);
    let mut last = None;
    for index in &phase.unit_indices {
        for timestamp in &view.units[*index].timestamps {
            work.check()?;
            #[expect(
                clippy::cast_precision_loss,
                reason = "legacy timestamp selection uses binary64 milliseconds"
            )]
            if (*timestamp as f64) < limit && last.is_none_or(|last| *timestamp > last) {
                last = Some(*timestamp);
            }
        }
    }
    let Some(last) = last else {
        return Ok(phase.end.clone());
    };
    match calendar::local_day(last, zone, work)
        .and_then(|day| observe::end(day, &TimelineInterval::Day))
    {
        Ok(last) => Ok(end.min(last).to_string()),
        Err(Error::Invalid(_)) => Ok(phase.end.clone()),
        Err(error) => Err(error),
    }
}

pub(super) fn build(
    view: &View<'_>,
    data: &ProjectTimeline,
    presentation: &AnalysisPresentation,
    live: &mut usize,
    work: &Work<'_>,
) -> Result<ResultSet> {
    let zone = timeline::zone(view)?;
    let (_, latest) = observe::selection(view)?;
    let mut rows = Vec::new();
    let mut domain = Vec::new();
    for phase in &data.phases {
        work.check()?;
        admit(
            768 + phase.id.len()
                + phase.topic_id.len().saturating_mul(2)
                + phase.topic_label.len()
                + phase.label.len(),
            live,
            work,
        )?;
        if !domain.contains(&phase.topic_id) {
            domain.push(phase.topic_id.clone());
        }
        rows.push(vec![
            Scalar::Text(phase.id.clone()),
            Scalar::Text(phase.topic_id.clone()),
            Scalar::Text(phase.topic_label.clone()),
            Scalar::Text(phase.label.clone()),
            Scalar::Text(phase.start.clone()),
            Scalar::Text(displayed_end(view, phase, &zone, latest, work)?),
            Scalar::Integer(
                i64::try_from(phase.unit_indices.len()).map_err(|_| {
                    Error::InvalidTopics("phase evidence exceeds signed row integer")
                })?,
            ),
        ]);
    }
    let mut chart = charts::hint(
        ChartKind::RangeBar,
        "start",
        "topic_id",
        "topic_id",
        "Project phases",
        domain,
    );
    chart.x_end = Some("end".to_owned());
    charts::build(
        view,
        vec![
            charts::column("phase_id", "VARCHAR"),
            charts::column("topic_id", "VARCHAR"),
            charts::column("topic_label", "VARCHAR"),
            charts::column("label", "VARCHAR"),
            charts::column("start", "DATE"),
            charts::column("end", "DATE"),
            charts::column("unit_count", "BIGINT"),
        ],
        rows,
        chart,
        presentation,
        data.warnings.clone(),
        work,
    )
}

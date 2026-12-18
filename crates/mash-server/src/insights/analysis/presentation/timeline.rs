//! Unit-period counts and mixture contributions, never interpolated activity.
use super::{
    AnalysisPresentation, Chart, ChartKind, Error, Result, ResultSet, Scalar, ScoreKind,
    TimelineInterval, Unit, View, Work, bounds, charts, label, topics,
};
use jiff::{civil::Date, tz::TimeZone};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn zone(view: &View<'_>) -> Result<TimeZone> {
    let name = view
        .provenance
        .request
        .time_zone
        .as_deref()
        .unwrap_or("UTC");
    if !mash_model::platform::time_zone::is_time_zone(name) {
        return Err(Error::Invalid("unknown canonical analysis time zone"));
    }
    TimeZone::get(name).map_err(|_| Error::Invalid("unavailable analysis time zone"))
}

pub(super) fn period(
    timestamp: i64,
    interval: &TimelineInterval,
    zone: &TimeZone,
    work: &Work<'_>,
) -> Result<Date> {
    let day = super::calendar::local_day(timestamp, zone, work)?;
    match interval {
        TimelineInterval::Day => Ok(day),
        TimelineInterval::Week => day
            .checked_sub(jiff::Span::new().days(i64::from(day.weekday().to_monday_zero_offset())))
            .map_err(|_| Error::Invalid("unusable timeline week")),
        TimelineInterval::Month => day
            .with()
            .day(1)
            .build()
            .map_err(|_| Error::Invalid("unusable timeline month")),
    }
}

/// Exact output key bound, avoiding timestamp×topic worst-case rejection when
/// many members touch the same calendar periods. No labels/metadata are copied.
pub(super) fn periods(
    view: &View<'_>,
    interval: &TimelineInterval,
    work: &Work<'_>,
) -> Result<BTreeSet<Date>> {
    let zone = zone(view)?;
    let mut periods = BTreeSet::new();
    for member in view.units {
        for timestamp in &member.timestamps {
            work.check()?;
            let date = period(*timestamp, interval, &zone, work)?;
            if !periods.contains(&date) {
                work.allocation(
                    view.input_bytes
                        .saturating_mul(16)
                        .saturating_add(periods.len().saturating_add(1).saturating_mul(128)),
                )?;
                periods.insert(date);
            }
        }
    }
    Ok(periods)
}

enum Total {
    Count(i64),
    Mixture(f64),
}
impl Total {
    fn add(&mut self, weight: f64, threshold: f64) -> Result<()> {
        match self {
            Self::Count(count) => {
                *count = count
                    .checked_add(i64::from(weight > 0.0 && weight >= threshold))
                    .ok_or(Error::Invalid("timeline count overflow"))?;
            }
            Self::Mixture(total) => {
                *total += weight;
                if !total.is_finite() {
                    return Err(Error::Invalid("nonfinite timeline total"));
                }
            }
        }
        Ok(())
    }
    fn scalar(self) -> Scalar {
        match self {
            Self::Count(count) => Scalar::Integer(count),
            Self::Mixture(weight) => Scalar::Number(weight),
        }
    }
}

pub(super) fn table(
    view: &View<'_>,
    interval: &TimelineInterval,
    presentation: &AnalysisPresentation,
    work: &Work<'_>,
) -> Result<ResultSet> {
    let counts = !matches!(view.score_kind, ScoreKind::Mixture);
    let visible = view.visible(presentation).count();
    let periods = if visible == 0 {
        BTreeSet::new()
    } else {
        periods(view, interval, work)?
    };
    let count = periods
        .len()
        .checked_mul(visible)
        .ok_or(topics::Error::Budget)?;
    let row_text = view
        .visible(presentation)
        .map(|topic| {
            topic
                .id
                .len()
                .saturating_add(label(topic, presentation).len())
        })
        .sum::<usize>();
    bounds::rows(
        view,
        count,
        row_text
            .saturating_mul(periods.len())
            .saturating_add(count.saturating_mul(10)),
        presentation,
        work,
    )?;
    let totals = accumulate(view, interval, presentation, work)?;
    let labels: BTreeMap<_, _> = view
        .visible(presentation)
        .map(|topic| (topic.id.as_str(), label(topic, presentation)))
        .collect();
    let mut rows = Vec::new();
    for ((period, topic), total) in totals {
        work.check()?;
        rows.push(vec![
            Scalar::Text(period.to_string()),
            Scalar::Text(topic.to_owned()),
            Scalar::Text(labels[topic].to_owned()),
            total.scalar(),
        ]);
    }
    let value = if counts {
        "matched_units"
    } else {
        "weighted_units"
    };
    let (chart, warning) = specification(view, interval, presentation, value);
    charts::build(
        view,
        vec![
            charts::column("period", "DATE"),
            charts::column("topic_id", "VARCHAR"),
            charts::column("label", "VARCHAR"),
            charts::column(value, if counts { "BIGINT" } else { "DOUBLE" }),
        ],
        rows,
        chart,
        presentation,
        vec![warning.to_owned()],
        work,
    )
}

fn accumulate<'a>(
    view: &'a View<'_>,
    interval: &TimelineInterval,
    presentation: &AnalysisPresentation,
    work: &Work<'_>,
) -> Result<BTreeMap<(Date, &'a str), Total>> {
    let visible = view.visible(presentation).count();
    let counts = !matches!(view.score_kind, ScoreKind::Mixture);
    let zone = if visible == 0 {
        TimeZone::UTC
    } else {
        zone(view)?
    };
    let mut totals: BTreeMap<(Date, &str), Total> = BTreeMap::new();
    for topic in view.visible(presentation) {
        let weights = view
            .weights
            .get(&topic.id)
            .filter(|weights| weights.len() == view.units.len())
            .ok_or(Error::Invalid(
                "topic weights do not match member identities",
            ))?;
        let threshold = topic.qualification.as_ref().map_or(
            view.provenance.request.controls.category_threshold,
            |qualification| qualification.threshold,
        );
        if !threshold.is_finite() {
            return Err(Error::Invalid("invalid topic threshold"));
        }
        for (member, weight) in view.units.iter().zip(weights) {
            work.check()?;
            if !weight.is_finite() {
                return Err(Error::Invalid("invalid timeline weight"));
            }
            let mut selected = BTreeSet::new();
            for timestamp in &member.timestamps {
                work.check()?;
                selected.insert(period(*timestamp, interval, &zone, work)?);
            }
            for date in selected {
                totals
                    .entry((date, topic.id.as_str()))
                    .or_insert_with(|| {
                        if counts {
                            Total::Count(0)
                        } else {
                            Total::Mixture(0.0)
                        }
                    })
                    .add(*weight, threshold)?;
            }
        }
    }
    Ok(totals)
}

fn specification(
    view: &View<'_>,
    interval: &TimelineInterval,
    presentation: &AnalysisPresentation,
    value: &str,
) -> (Chart, &'static str) {
    let categories = matches!(view.score_kind, ScoreKind::CosineSimilarity);
    let counts = !matches!(view.score_kind, ScoreKind::Mixture);
    let domain = view
        .visible(presentation)
        .map(|topic| label(topic, presentation).to_owned())
        .collect();
    let mut chart = charts::hint(
        if categories {
            ChartKind::Line
        } else {
            ChartKind::StackedArea
        },
        "period",
        value,
        "label",
        "Themes over time",
        domain,
    );
    let unit = match view.unit {
        Unit::Chat => "chat",
        Unit::Turn => "turn",
    };
    let interval = match interval {
        TimelineInterval::Day => "day",
        TimelineInterval::Week => "week",
        TimelineInterval::Month => "month",
    };
    let title = if counts {
        format!("{unit}-{interval}s")
    } else {
        format!("weighted {unit}-{interval}s")
    };
    let mut characters = title.chars();
    chart.y_title = Some(
        characters
            .next()
            .map_or_default(|first| first.to_ascii_uppercase().to_string())
            + characters.as_str(),
    );
    let warning = match view.score_kind {
        ScoreKind::Assignment => {
            "Assigned units are counted in every period containing selected dialogue; totals across periods may exceed the summary."
        }
        ScoreKind::CosineSimilarity => {
            "Matching units are counted in every period containing selected dialogue; categories can overlap."
        }
        ScoreKind::Mixture => {
            "Each unit contributes its topic weight in every period containing selected dialogue; totals may exceed the summary."
        }
    };
    (chart, warning)
}

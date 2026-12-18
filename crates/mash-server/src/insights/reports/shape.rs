//! Standalone stored-definition shape, without executing SQL or old methods.
use super::{Definition, Error, Result, Saved, Work};
use mash_protocol::{
    analytics::Scalar,
    insights::{
        Chart, analysis, analysis_result,
        reports::{Period, ReportResult},
    },
};

fn text(value: &str, minimum: usize, maximum: usize) -> bool {
    let length = value.chars().take(maximum + 1).count();
    (minimum..=maximum).contains(&length)
}
fn nonblank(value: &str) -> bool {
    !value
        .trim_matches(super::super::analysis::prepare::python::space)
        .is_empty()
}
pub(super) fn name(value: &str) -> Result<()> {
    if !text(value, 1, 160) || !nonblank(value) {
        return Err(Error::InvalidDefinition(
            "Report names require 1 to 160 nonblank characters.",
        ));
    }
    Ok(())
}

pub(super) fn definition(value: &Definition, work: &Work<'_>) -> Result<()> {
    work.check()?;
    name(&value.name)?;
    name(&value.collection)?;
    if value.sql.is_some() == value.analysis.is_some() {
        return Err(Error::InvalidDefinition(
            "A saved view requires exactly one query or analysis.",
        ));
    }
    if value
        .sql
        .as_ref()
        .is_some_and(|sql| !text(sql, 1, 100_000) || !nonblank(sql))
    {
        return Err(Error::InvalidDefinition(
            "A saved query requires 1 to 100000 nonblank characters.",
        ));
    }
    if !mash_model::platform::time_zone::is_time_zone(&value.time_zone) {
        return Err(Error::InvalidDefinition("Choose a known IANA time zone."));
    }
    match &value.period {
        Some(Period::Fixed { start, end }) => {
            let date = |text: &str| {
                text.parse::<jiff::civil::Date>()
                    .ok()
                    .filter(|date| (1..=9999).contains(&date.year()) && text.len() == 10)
            };
            if date(start)
                .zip(date(end))
                .is_none_or(|(start, end)| start >= end)
            {
                return Err(Error::InvalidDefinition(
                    "The end date must follow the start date.",
                ));
            }
        }
        Some(Period::Rolling { days }) if !(1..=36_500).contains(days) => {
            return Err(Error::InvalidDefinition(
                "Rolling periods require 1 to 36500 days.",
            ));
        }
        _ => {}
    }
    for scalar in value.parameters.values() {
        work.check()?;
        if matches!(scalar, Scalar::Number(number) if !number.is_finite()) {
            return Err(Error::InvalidDefinition(
                "Numeric parameters must be finite.",
            ));
        }
    }
    if let Some(scope) = &value.selection
        && (scope.chats.is_some() && scope.turns.is_some()
            || scope
                .start
                .zip(scope.end)
                .is_some_and(|(start, end)| start >= end))
    {
        return Err(Error::InvalidDefinition("Invalid report selection."));
    }
    analysis_shape(value, work)?;
    for label in &value.analysis_presentation.labels {
        work.check()?;
        if !nonblank(&label.signature) || !nonblank(&label.label) {
            return Err(Error::InvalidDefinition("Invalid analysis presentation."));
        }
    }
    for color in &value.analysis_presentation.word_colors {
        work.check()?;
        if !nonblank(&color.term) {
            return Err(Error::InvalidDefinition("Invalid analysis presentation."));
        }
    }
    value
        .analysis_presentation
        .validate()
        .map_err(|_| Error::InvalidDefinition("Invalid analysis presentation."))?;
    if let Some(chart) = &value.chart {
        chart_shape(chart)?;
    }
    work.check()?;
    Ok(())
}

fn analysis_shape(value: &Definition, work: &Work<'_>) -> Result<()> {
    if let Some(options) = &value.analysis {
        if value.selection.is_some() {
            return Err(Error::InvalidDefinition(
                "Set analysis selection within the analysis options.",
            ));
        }
        if !matches!(
            options.action,
            analysis::Action::Topics | analysis::Action::Clusters
        ) {
            return Err(Error::InvalidDefinition(
                "Save a topics or clusters analysis.",
            ));
        }
        // The established shared validator clones the canonical selection and
        // builds small uniqueness sets. Admit that live scratch first.
        work.allocation(
            super::bounds::definition(value, work)?
                .saturating_mul(2)
                .saturating_add(64 * 1024),
        )?;
        let controls = &options.controls;
        for term in controls
            .exclude_terms
            .iter()
            .chain(&controls.label_exclude_terms)
        {
            work.check()?;
            if !nonblank(term) {
                return Err(Error::InvalidDefinition("Invalid saved analysis options."));
            }
        }
        if controls
            .focus
            .as_ref()
            .is_some_and(|focus| !nonblank(&focus.description))
        {
            return Err(Error::InvalidDefinition("Invalid saved analysis options."));
        }
        for category in &controls.categories {
            work.check()?;
            if [&category.id, &category.name, &category.description]
                .iter()
                .any(|text| !nonblank(text))
                || category.examples.iter().any(|text| !nonblank(text))
            {
                return Err(Error::InvalidDefinition("Invalid saved analysis options."));
            }
        }
        // Validation deliberately omits the execution retirement guard. An old
        // saved definition keeps its original algorithm and remains readable.
        analysis::validation::validate(options)
            .map_err(|_| Error::InvalidDefinition("Invalid saved analysis options."))?;
    }
    Ok(())
}

fn chart_shape(value: &Chart) -> Result<()> {
    let valid = value.orientation.is_some()
        && value.overflow.is_some()
        && text(&value.x, 1, 256)
        && [&value.y, &value.x_end, &value.color, &value.facet]
            .iter()
            .all(|field| field.as_ref().is_none_or(|field| text(field, 1, 256)))
        && value
            .title
            .as_ref()
            .is_none_or(|title| text(title, 0, 1000))
        && [&value.x_title, &value.y_title]
            .iter()
            .all(|field| field.as_ref().is_none_or(|field| text(field, 0, 256)))
        && value
            .color_domain
            .as_ref()
            .is_none_or(|domain| domain.len() <= 100)
        && value
            .tooltip
            .as_ref()
            .is_none_or(|tooltip| tooltip.len() <= 32)
        && value.bins.as_ref().is_none_or(|bins| {
            (2..=201).contains(&bins.len()) && bins.iter().all(|number| number.is_finite())
        });
    if !valid {
        return Err(Error::InvalidDefinition("Invalid saved chart shape."));
    }
    // ChartSpec's stored shape does not check row-dependent chart semantics.
    Ok(())
}

pub(super) fn saved(value: &Saved, id: &str, work: &Work<'_>) -> Result<()> {
    if value.format_version != 2 || value.revision == 0 {
        return Err(Error::InvalidReport(
            "The saved report format is unsupported.",
        ));
    }
    if value.id != id {
        return Err(Error::InvalidReport(
            "The saved report identity does not match.",
        ));
    }
    if let Some(ReportResult::Analysis(result)) = &value.result
        && !matches!(
            result.as_ref(),
            analysis_result::Result::Topics {
                format_version: 1,
                ..
            } | analysis_result::Result::Clusters {
                format_version: 1,
                ..
            }
        )
    {
        return Err(Error::InvalidReport(
            "The saved report format is unsupported.",
        ));
    }
    definition(&value.definition, work).map_err(|error| match error {
        Error::Work(error) => Error::Work(error),
        _ => Error::InvalidReport("The saved report format is unsupported."),
    })
}

//! Released saved-view date binding, reusing the actual fold-zero resolver.
use super::{Error, Query, Result, Scalar, Work, analysis, remaining};
use crate::insights::reports::{bounds, documents};
use mash_protocol::insights::{
    documents::DateRange,
    reports::{Definition, Period},
};

pub(super) fn parameters(
    value: &Definition,
    now: jiff::Timestamp,
    work: &Work<'_>,
) -> Result<std::collections::BTreeMap<String, Scalar>> {
    // Cloning parameters and date strings is admitted beside the definition.
    let child = remaining(work, bounds::definition(value, work)?.saturating_mul(2))?;
    let mut parameters = value.parameters.clone();
    let range = match &value.period {
        None => return Ok(parameters),
        Some(Period::Fixed { start, end }) => {
            let end: jiff::civil::Date = end.parse().map_err(|_| Error::InvalidRequest)?;
            let through = end
                .checked_sub(jiff::Span::new().days(1))
                .map_err(|_| Error::InvalidRequest)?;
            DateRange::Fixed {
                start: start.clone(),
                through: through.to_string(),
            }
        }
        Some(Period::Rolling { days }) => DateRange::Rolling { days: *days },
    };
    let resolved = documents::resolve(&range, &value.time_zone, now, &child)?;
    parameters.insert("from".into(), Scalar::Text(resolved.original.start));
    parameters.insert("to".into(), Scalar::Text(resolved.original.end));
    Ok(parameters)
}

pub(super) fn query(value: &Definition, now: jiff::Timestamp, work: &Work<'_>) -> Result<Query> {
    work.allocation(bounds::definition(value, work)?.saturating_mul(2))?;
    Ok(Query {
        nodes: value.nodes.clone(),
        selection: value.selection.clone(),
        sql: value.sql.clone().ok_or(Error::InvalidRequest)?,
        parameters: parameters(value, now, work)?,
        limits: mash_protocol::analytics::Limits::default(),
        chart: value.chart.clone(),
    })
}

pub(super) fn analysis(
    value: &Definition,
    now: jiff::Timestamp,
    work: &Work<'_>,
) -> Result<Option<analysis::Options>> {
    let Some(options) = &value.analysis else {
        return Ok(None);
    };
    let child = remaining(work, bounds::options(options, work)?)?;
    let mut options = options.clone();
    if value.period.is_some() {
        let parameters = parameters(value, now, &child)?;
        let date = |key| match parameters.get(key) {
            Some(Scalar::Text(text)) => Ok(Some(text.clone())),
            _ => Err(Error::InvalidRequest),
        };
        options.selection.start = date("from")?;
        options.selection.end = date("to")?;
    }
    Ok(Some(options))
}

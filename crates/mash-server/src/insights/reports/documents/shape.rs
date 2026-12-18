//! Released document shape and canonical scope, without reading history.
use super::{Definition, Result, Work, invalid};
use mash_protocol::insights::documents::{DateRange, ReportSection, Scope};

pub(super) fn date(value: &str) -> Result<jiff::civil::Date> {
    if value.len() != 10 {
        return Err(invalid("Choose an ISO calendar date."));
    }
    value
        .parse::<jiff::civil::Date>()
        .ok()
        .filter(|date| value.len() == 10 && (1..=9999).contains(&date.year()))
        .ok_or_else(|| invalid("Choose a calendar date between years 1 and 9999."))
}
fn blank(value: &str, work: &Work<'_>) -> Result<bool> {
    for (index, character) in value.chars().enumerate() {
        if index % 4096 == 0 {
            work.check()?;
        }
        if !crate::insights::analysis::prepare::python::space(character) {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(super) fn range(value: &DateRange) -> Result<()> {
    match value {
        DateRange::Month { month, offset } => {
            if !(-1200..=0).contains(offset)
                || month
                    .as_ref()
                    .is_some_and(|month| date(month).map_or(true, |date| date.day() != 1))
            {
                return Err(invalid(
                    "Choose a first-of-month date and an offset between -1200 and zero.",
                ));
            }
        }
        DateRange::Fixed { start, through } => {
            let start = date(start)?;
            let through = date(through)?;
            let days = start
                .until(through)
                .map_err(|_| invalid("Invalid calendar range."))?
                .get_days();
            if !(0..366).contains(&days) {
                return Err(invalid("Choose one to 366 calendar days."));
            }
        }
        DateRange::Rolling { days } if !(1..=366).contains(days) => {
            return Err(invalid("Choose one to 366 calendar days."));
        }
        DateRange::Rolling { .. } => {}
    }
    Ok(())
}
pub(super) fn definition(value: &Definition, work: &Work<'_>) -> Result<()> {
    work.check()?;
    super::super::shape::name(&value.name)?;
    if !mash_model::platform::time_zone::is_time_zone(&value.time_zone) {
        return Err(invalid("Choose a known IANA time zone."));
    }
    range(&value.period)?;
    scope(&value.scope, work)?;
    if !(1..=40).contains(&value.sections.len()) {
        return Err(invalid("Choose one to 40 report sections."));
    }
    let mut enabled = false;
    // At most 40 entries; avoid allocating a uniqueness set.
    for (index, section) in value.sections.iter().enumerate() {
        work.check()?;
        let (id, active) = match section {
            ReportSection::Builtin {
                id, kind, enabled, ..
            } => {
                if value.sections[..index].iter().any(|previous| {
                    matches!(previous,
                    ReportSection::Builtin { kind: other, .. } if kind == other)
                }) {
                    return Err(invalid("Include a built-in section only once."));
                }
                (id, enabled)
            }
            ReportSection::Chart {
                id,
                chart_id,
                chart_revision,
                definition,
                enabled,
                ..
            } => {
                super::super::files::path(std::path::Path::new(""), chart_id)?;
                if *chart_revision == 0 {
                    return Err(invalid("A pinned chart needs a positive revision."));
                }
                super::super::shape::definition(definition, work)?;
                (id, enabled)
            }
            ReportSection::Question {
                id,
                question,
                enabled,
                ..
            } => {
                if !(1..=500).contains(&question.chars().take(501).count())
                    || blank(question, work)?
                {
                    return Err(invalid(
                        "Write a nonblank question of at most 500 characters.",
                    ));
                }
                (id, enabled)
            }
        };
        if id.is_empty()
            || id.len() > 64
            || !id.as_bytes()[0].is_ascii_lowercase()
            || !id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
            })
        {
            return Err(invalid("Invalid report section identifier."));
        }
        if value.sections[..index]
            .iter()
            .any(|previous| section_id(previous) == id)
        {
            return Err(invalid("Every section needs its own identifier."));
        }
        enabled |= active;
    }
    if !enabled {
        return Err(invalid("Include at least one enabled section."));
    }
    Ok(())
}
fn section_id(value: &ReportSection) -> &str {
    match value {
        ReportSection::Builtin { id, .. }
        | ReportSection::Chart { id, .. }
        | ReportSection::Question { id, .. } => id,
    }
}
fn scope(value: &Scope, work: &Work<'_>) -> Result<()> {
    for values in [
        &value.nodes,
        &value.projects,
        &value.exporters,
        &value.sources,
        &value.topics,
        &value.subjects,
    ]
    .into_iter()
    .flatten()
    {
        if !(1..=1000).contains(&values.len()) {
            return Err(invalid("Choose one to 1000 scope identifiers."));
        }
        for value in values {
            work.check()?;
            if blank(value, work)? {
                return Err(invalid("A scope identifier cannot be blank."));
            }
        }
    }
    if value
        .agents
        .as_ref()
        .is_some_and(|values| !(1..=1000).contains(&values.len()))
    {
        return Err(invalid("Choose one to 1000 agents."));
    }
    Ok(())
}
pub(super) fn canonical(value: &mut Definition, work: &Work<'_>) -> Result<()> {
    definition(value, work)?;
    canonical_scope(&mut value.scope, work)
}

/// Input shape was already validated; ordering itself allocates no scratch.
pub(super) fn canonical_scope(scope: &mut Scope, work: &Work<'_>) -> Result<()> {
    for values in [
        &mut scope.nodes,
        &mut scope.projects,
        &mut scope.exporters,
        &mut scope.sources,
        &mut scope.topics,
        &mut scope.subjects,
    ]
    .into_iter()
    .flatten()
    {
        work.check()?;
        canonical_identifiers(values, work)?;
    }
    if let Some(agents) = &mut scope.agents {
        agents.sort_unstable_by_key(|agent| agent.as_str());
        agents.dedup();
    }
    Ok(())
}

fn compare(left: &str, right: &str, work: &Work<'_>) -> Result<std::cmp::Ordering> {
    for (left, right) in left
        .as_bytes()
        .chunks(4096)
        .zip(right.as_bytes().chunks(4096))
    {
        work.check()?;
        let order = left.cmp(right);
        if !order.is_eq() {
            return Ok(order);
        }
    }
    Ok(left.len().cmp(&right.len()))
}

/// Concrete in-place identifier ordering. Identifiers have no text-length
/// bound, so comparison must poll inside common prefixes, and sorting must
/// return a typed interruption rather than changing a std comparator's order.
fn canonical_identifiers(values: &mut Vec<String>, work: &Work<'_>) -> Result<()> {
    fn sift(values: &mut [String], mut root: usize, end: usize, work: &Work<'_>) -> Result<()> {
        while root * 2 + 1 < end {
            let mut child = root * 2 + 1;
            if child + 1 < end && compare(&values[child], &values[child + 1], work)?.is_lt() {
                child += 1;
            }
            if !compare(&values[root], &values[child], work)?.is_lt() {
                break;
            }
            values.swap(root, child);
            root = child;
        }
        Ok(())
    }
    let length = values.len();
    for root in (0..length / 2).rev() {
        sift(values, root, length, work)?;
    }
    for end in (1..values.len()).rev() {
        work.check()?;
        values.swap(0, end);
        sift(values, 0, end, work)?;
    }
    let mut retained = 0;
    for read in 0..values.len() {
        work.check()?;
        if retained == 0 || !compare(&values[retained - 1], &values[read], work)?.is_eq() {
            values.swap(retained, read);
            retained += 1;
        }
    }
    values.truncate(retained);
    Ok(())
}

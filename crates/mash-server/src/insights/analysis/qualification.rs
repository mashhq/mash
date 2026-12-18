//! Source-qualified support for fitted themes and supplied categories.
#[path = "qualification/signature.rs"]
#[cfg(test)]
mod signature;
use super::topics::{Error, Work};
use mash_protocol::insights::analysis::{
    PreparedUnit, Qualification, QualificationReason, QualificationStatus, TopicQualification,
    UnitRef,
};
#[cfg(test)]
pub(super) use signature::signature;
use std::collections::BTreeSet;

struct Evidence<'a> {
    reference: &'a UnitRef,
    timestamps: &'a [i64],
    project: Option<&'a str>,
    project_known: bool,
}

pub(super) fn prepared(
    units: &[PreparedUnit],
    weights: &[f64],
    settings: &Qualification,
    category_threshold: Option<f64>,
    work: &Work<'_>,
) -> Result<TopicQualification, Error> {
    qualify(
        units.iter().map(|unit| Evidence {
            reference: &unit.reference,
            timestamps: &unit.timestamps,
            project: unit.project.as_deref(),
            project_known: true,
        }),
        weights,
        settings,
        category_threshold,
        work,
    )
}

#[cfg(test)]
pub(super) fn members(
    units: &[mash_protocol::insights::analysis::Member],
    weights: &[f64],
    settings: &Qualification,
    category_threshold: Option<f64>,
    work: &Work<'_>,
) -> Result<TopicQualification, Error> {
    qualify(
        units.iter().map(|unit| Evidence {
            reference: &unit.reference,
            timestamps: &unit.timestamps,
            project: unit.project.as_deref(),
            project_known: unit.project_known,
        }),
        weights,
        settings,
        category_threshold,
        work,
    )
}

fn qualify<'a>(
    units: impl ExactSizeIterator<Item = Evidence<'a>> + Clone,
    weights: &[f64],
    settings: &Qualification,
    category_threshold: Option<f64>,
    work: &Work<'_>,
) -> Result<TopicQualification, Error> {
    work.check()?;
    let category_threshold = category_threshold.unwrap_or(0.0);
    if units.len() != weights.len()
        || !(1..=100_000).contains(&settings.min_units)
        || !(1..=100_000).contains(&settings.min_chats)
        || settings.min_days > 100_000
        || settings.min_projects > 100_000
        || !settings.min_weight.is_finite()
        || !(0.0..=1.0).contains(&settings.min_weight)
        || !category_threshold.is_finite()
        || !(0.0..=1.0).contains(&category_threshold)
        || weights.iter().any(|weight| !weight.is_finite())
    {
        return Err(Error::Invalid("invalid topic qualification inputs"));
    }
    let threshold = settings.min_weight.max(category_threshold);
    // Sets borrow identities and project names, rather than copying history.
    // Charge conservative tree-node space before constructing any of them.
    let mut bytes = units.len().checked_mul(512).ok_or(Error::Budget)?;
    for (index, unit) in units.clone().enumerate() {
        if index % 256 == 0 {
            work.check()?;
        }
        bytes = unit
            .timestamps
            .len()
            .checked_mul(64)
            .and_then(|days| bytes.checked_add(days))
            .ok_or(Error::Budget)?;
    }
    work.allocation(bytes)?;
    let mut chats = BTreeSet::new();
    let mut days = BTreeSet::new();
    let mut projects = BTreeSet::new();
    let mut count = 0_u64;
    let mut projects_complete = true;
    for (index, (unit, weight)) in units.zip(weights).enumerate() {
        if index % 256 == 0 {
            work.check()?;
        }
        if *weight <= 0.0 || *weight < threshold {
            continue;
        }
        count += 1;
        chats.insert((
            unit.reference.source_id.as_str(),
            unit.reference.chat_id.as_str(),
        ));
        for (index, timestamp) in unit.timestamps.iter().enumerate() {
            if index % 256 == 0 {
                work.check()?;
            }
            days.insert(*timestamp);
        }
        if let Some(project) = unit.project.filter(|project| !project.is_empty()) {
            projects.insert(project);
        }
        projects_complete &= unit.project_known;
    }
    let chats = u64::try_from(chats.len()).map_err(|_| Error::Budget)?;
    let days = u64::try_from(days.len()).map_err(|_| Error::Budget)?;
    let projects = u64::try_from(projects.len()).map_err(|_| Error::Budget)?;
    let mut reasons = Vec::new();
    // Keep historical presentation order, independently of the enum's order.
    if chats < u64::from(settings.min_chats) {
        reasons.push(QualificationReason::MinChats);
    }
    if days < u64::from(settings.min_days) {
        reasons.push(QualificationReason::MinDays);
    }
    if projects < u64::from(settings.min_projects) {
        reasons.push(QualificationReason::MinProjects);
    }
    if count < u64::from(settings.min_units) {
        reasons.push(QualificationReason::MinUnits);
    }
    Ok(TopicQualification {
        status: if reasons.is_empty() {
            QualificationStatus::Qualified
        } else {
            QualificationStatus::Excluded
        },
        chats,
        days,
        projects,
        units: count,
        threshold,
        reasons,
        projects_complete,
    })
}

#[cfg(test)]
#[path = "qualification/tests.rs"]
mod tests;

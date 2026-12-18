//! Independently written sections reuse the reflection's evidence checks.
#[cfg(test)]
pub(in crate::insights::reflection) mod lookup;
#[cfg(test)]
pub(in crate::insights) mod service;
pub(super) mod storage;
#[cfg(test)]
mod tests;

#[cfg(test)]
use super::{Work, checks, history::PeriodHistory};
#[cfg(test)]
use mash_protocol::insights::{
    document_sections::{Draft, Provenance},
    reflection::{Context, Via, Writeup, WriteupKind},
};

/// Move every paid written field; adopting a month never invents or drops prose.
#[cfg(test)]
pub(super) fn split(value: Writeup) -> [Draft; 9] {
    [
        Draft::Summary {
            headline: value.headline,
            summary: value.summary,
        },
        Draft::Topics {
            topics: value.topics,
        },
        Draft::Priorities { areas: value.areas },
        Draft::Observations {
            observations: value.observations,
        },
        Draft::Projects {
            projects: value.projects,
        },
        Draft::Friction {
            frictions: value.frictions,
        },
        Draft::Automations {
            automations: value.automations,
        },
        Draft::Questions {
            questions: value.questions,
        },
        Draft::TimePattern {
            time_pattern: value.time_pattern,
            time_pattern_icon: value.time_pattern_icon,
        },
    ]
}

/// The empty envelope limits validation to the section the person requested.
/// All payloads move into it, rather than duplicating untrusted nested strings.
#[cfg(test)]
pub(super) fn as_writeup(draft: Draft, provenance: Provenance) -> Writeup {
    let mut value = Writeup {
        kind: WriteupKind::Reflection,
        format_version: 2,
        period: provenance.period,
        source_revision: provenance.source_revision,
        generated_by: provenance.generated_by,
        generated_at: provenance.generated_at,
        headline: String::new(),
        summary: String::new(),
        topics: Vec::new(),
        areas: Vec::new(),
        observations: Vec::new(),
        projects: Vec::new(),
        frictions: Vec::new(),
        automations: Vec::new(),
        questions: Vec::new(),
        time_pattern: None,
        time_pattern_icon: None,
    };
    match draft {
        Draft::Summary { headline, summary } => {
            value.headline = headline;
            value.summary = summary;
        }
        Draft::Topics { topics } => value.topics = topics,
        Draft::Priorities { areas } => value.areas = areas,
        Draft::Observations { observations } => value.observations = observations,
        Draft::Projects { projects } => value.projects = projects,
        Draft::Friction { frictions } => value.frictions = frictions,
        Draft::Automations { automations } => value.automations = automations,
        Draft::Questions { questions } => value.questions = questions,
        Draft::TimePattern {
            time_pattern,
            time_pattern_icon,
        } => {
            value.time_pattern = time_pattern;
            value.time_pattern_icon = time_pattern_icon;
        }
    }
    value
}

#[cfg(test)]
pub(super) fn checked(
    draft: Draft,
    provenance: Provenance,
    history: &PeriodHistory<'_>,
    facts: &Context,
    work: &Work<'_>,
) -> checks::Result<Draft> {
    work.check()?;
    if provenance.generated_by.via != Via::Mashy {
        return Err(checks::Error::InvalidWriteup(
            "Report sections are written by Mashy.".into(),
        ));
    }
    if provenance.source_revision != history.dataset.source_revision {
        return Err(checks::Error::InvalidWriteup(
            "The section's history revision changed.".into(),
        ));
    }
    let field = match &draft {
        Draft::Summary { .. } => checks::Field::Summary,
        Draft::Topics { .. } => checks::Field::Topics,
        Draft::Priorities { .. } => checks::Field::Areas,
        Draft::Observations { .. } => checks::Field::Observations,
        Draft::Projects { .. } => checks::Field::Projects,
        Draft::Friction { .. } => checks::Field::Frictions,
        Draft::Automations { .. } => checks::Field::Automations,
        Draft::Questions { .. } => checks::Field::Questions,
        Draft::TimePattern { .. } => checks::Field::TimePattern,
    };
    let mut value = as_writeup(draft, provenance);
    checks::validate(&value, history, facts, Some(&[field]), work)?;
    checks::with_counts_and_shares(&mut value, history, facts, work)?;
    if field == checks::Field::Areas {
        checks::with_priority_shares(&mut value, history, facts, work)?;
    }
    // Extract the selected field by moving it out of the measured envelope.
    let index = field as usize;
    split(value)
        .into_iter()
        .nth(index)
        .ok_or_else(|| checks::Error::InvalidWriteup("Unknown written section.".into()))
}

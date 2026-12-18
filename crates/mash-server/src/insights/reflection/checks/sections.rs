//! Application checks for areas, project habits, fixes and repeat-backed drafts.
mod areas;
pub(super) mod automations;
pub(super) mod projects;

use super::super::history::PeriodHistory;
use super::{Check, Field, Result, text};
use mash_protocol::insights::reflection::{Context, Writeup};

pub(super) fn validate(
    writeup: &Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    selected: &impl Fn(Field) -> bool,
    check: &mut Check<'_, '_>,
) -> Result<()> {
    if selected(Field::Areas) {
        areas::validate(writeup, history, facts, check)?;
    }
    if selected(Field::Projects) {
        projects::validate(writeup, history, facts, check)?;
    }
    if selected(Field::Frictions) {
        check.count("frictions", writeup.frictions.len(), 1, 3)?;
        for (index, friction) in writeup.frictions.iter().enumerate() {
            check.work.check()?;
            let field = format!("frictions[{index}]");
            check.text(&format!("{field}.title"), &friction.title, 90)?;
            check.text(&format!("{field}.detail"), &friction.detail, 240)?;
            check.evidence(&format!("{field}.evidence"), &friction.evidence, history)?;
            check.text(&format!("{field}.fix.title"), &friction.fix.title, 120)?;
            check.text(&format!("{field}.fix.detail"), &friction.fix.detail, 240)?;
            check.count(
                &format!("{field}.fix.actions"),
                friction.fix.actions.len(),
                0,
                3,
            )?;
            for (position, action) in friction.fix.actions.iter().enumerate() {
                text::suggested(&format!("{field}.fix.actions[{position}]"), action, check)?;
            }
        }
    }
    if selected(Field::Automations) {
        automations::validate(writeup, history, facts, check)?;
    }
    Ok(())
}

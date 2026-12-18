//! Deterministic checks of a model's writing against canonical masked dialogue.
mod bounds;
mod counts;
mod sections;
mod text;
mod topics;
pub(super) use bounds::writeup_bytes;

use super::{Work, history::PeriodHistory, period};
use mash_protocol::insights::reflection::{Context, Writeup};

#[derive(Debug)]
pub(super) enum Error {
    History(super::Error),
    InvalidWriteup(String),
}
pub(super) type Result<T> = std::result::Result<T, Error>;
impl From<super::Error> for Error {
    fn from(error: super::Error) -> Self {
        Self::History(error)
    }
}
impl From<super::topics::Error> for Error {
    fn from(error: super::topics::Error) -> Self {
        Self::History(error.into())
    }
}

/// A partial correction still checks the period header and every icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Summary,
    Topics,
    Areas,
    Observations,
    Projects,
    Frictions,
    Automations,
    Questions,
    TimePattern,
}

struct Check<'a, 'b> {
    work: &'a Work<'b>,
    retained: usize,
    problems: Vec<String>,
    problem_bytes: usize,
}
impl Check<'_, '_> {
    fn push(&mut self, field: &str, problem: &str) -> Result<()> {
        self.work.check()?;
        let length = field.len().saturating_add(problem.len()).saturating_add(2);
        let slots = self
            .problems
            .capacity()
            .saturating_add(self.problems.len().saturating_add(1));
        self.work.allocation(
            self.retained
                .saturating_add(self.problem_bytes)
                .saturating_add(length.saturating_mul(2))
                .saturating_add(slots.saturating_mul(size_of::<String>())),
        )?;
        self.problems
            .try_reserve_exact(1)
            .map_err(|_| super::topics::Error::Budget)?;
        self.work.allocation(
            self.retained
                .saturating_add(self.problem_bytes)
                .saturating_add(length.saturating_mul(2))
                .saturating_add(self.problems.capacity().saturating_mul(size_of::<String>())),
        )?;
        let value = format!("{field}: {problem}");
        self.problem_bytes = self.problem_bytes.saturating_add(value.capacity());
        self.problems.push(value);
        Ok(())
    }
    fn text(&mut self, field: &str, value: &str, limit: usize) -> Result<()> {
        if let Some(problem) = text::problem(value, limit, self.work)? {
            self.push(field, &problem)?;
        }
        Ok(())
    }
    fn count(&mut self, field: &str, length: usize, low: usize, high: usize) -> Result<()> {
        self.work.check()?;
        if !(low..=high).contains(&length) {
            self.push(field, &format!("must hold {low} to {high} items."))?;
        }
        Ok(())
    }
    fn evidence(
        &mut self,
        field: &str,
        quotes: &[mash_protocol::insights::reflection::Quote],
        history: &PeriodHistory<'_>,
    ) -> Result<()> {
        self.count(field, quotes.len(), 1, 5)?;
        for (index, quote) in quotes.iter().enumerate() {
            if let Some(problem) = text::citation_problem(quote, history, self.work)? {
                self.push(&format!("{field}[{index}]"), problem)?;
            }
        }
        Ok(())
    }
}

pub(super) fn validate(
    writeup: &Writeup,
    history: &PeriodHistory<'_>,
    facts: &Context,
    fields: Option<&[Field]>,
    work: &Work<'_>,
) -> Result<()> {
    let retained = bounds::admit(writeup, history, facts, work)?;
    let mut check = Check {
        work,
        retained,
        problems: Vec::new(),
        problem_bytes: 0,
    };
    if let Some((field, problem)) = text::header(writeup, history, work)? {
        check.push(field, &problem)?;
    }
    let mut chosen = [fields.is_none(); 9];
    if let Some(fields) = fields {
        work.allocation(retained.saturating_add(size_of_val(fields)))?;
        for field in fields {
            work.check()?;
            chosen[*field as usize] = true;
        }
    }
    let selected = |field: Field| chosen[field as usize];
    if selected(Field::Summary) {
        check.text("headline", &writeup.headline, 90)?;
        check.text("summary", &writeup.summary, 400)?;
    }
    if selected(Field::Topics) {
        topics::validate(writeup, history, facts, &mut check)?;
    }
    if selected(Field::Observations) {
        check.count("observations", writeup.observations.len(), 1, 3)?;
        for (index, item) in writeup.observations.iter().enumerate() {
            let field = format!("observations[{index}]");
            check.text(&format!("{field}.title"), &item.title, 90)?;
            check.text(&format!("{field}.detail"), &item.detail, 240)?;
            check.evidence(&format!("{field}.evidence"), &item.evidence, history)?;
        }
    }
    sections::validate(writeup, history, facts, &selected, &mut check)?;
    if selected(Field::Questions) {
        check.count("questions", writeup.questions.len(), 2, 3)?;
        for (index, item) in writeup.questions.iter().enumerate() {
            check.text(&format!("questions[{index}].text"), &item.text, 140)?;
            check.text(&format!("questions[{index}].prompt"), &item.prompt, 600)?;
        }
    }
    if selected(Field::TimePattern)
        && let Some(value) = &writeup.time_pattern
    {
        check.text("time_pattern", value, 160)?;
    }
    text::icons(writeup, &mut check)?;
    if check.problems.is_empty() {
        return Ok(());
    }
    let length = check.problem_bytes.saturating_add(check.problems.len());
    work.allocation(
        retained
            .saturating_add(check.problem_bytes)
            .saturating_add(
                check
                    .problems
                    .capacity()
                    .saturating_mul(size_of::<String>()),
            )
            .saturating_add(length.saturating_mul(2)),
    )?;
    Err(Error::InvalidWriteup(check.problems.join("\n")))
}

#[cfg(test)]
pub(super) use counts::with_priority_shares;
pub(super) use counts::{still_cited, with_counts_and_shares, with_shares};

#[cfg(test)]
mod tests;

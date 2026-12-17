//! The checks a plan passes before anything runs: its outcome agrees with
//! what it holds, steps come cheapest first and read only earlier steps of
//! a kind they can use, and every word list, size and count is capped.
use super::plan::{
    AggregateOp, MAX_ALTERNATIVES, MAX_STEPS, MAX_SUBQUERIES, Measure, Method, Outcome, Plan,
    Slots, Step, valid_id,
};
use crate::AppError;

/// Words one lookup matches.
pub const MAX_WORDS: usize = 12;
/// Chats a model may read in one `read_chats` step.
pub const MAX_READ_CHATS: u32 = 12;
/// Measures, aggregates, groupings and filters of one measure step.
const MAX_MEASURE_PARTS: usize = 4;
/// Characters of a model-written SELECT.
const MAX_SQL: usize = 4000;

impl Plan {
    /// Check the plan, its alternatives and their steps. Measure steps'
    /// fields are compiled against the catalogue by `planner::checked`.
    pub fn validate(&self) -> Result<(), AppError> {
        self.problems()
            .map_err(|problem| AppError::usage(format!("question plan: {problem}")))
    }

    fn problems(&self) -> Result<(), String> {
        if !short(&self.interpretation, 300) {
            return Err("interpretation: one sentence of at most 300 characters".into());
        }
        check_slots(&self.slots)?;
        match self.outcome {
            Outcome::Answer if self.saved.is_some() => {
                if !self.steps.is_empty() {
                    return Err("a saved method brings its own steps: leave steps empty".into());
                }
            }
            Outcome::Answer => check_steps(&self.steps)?,
            Outcome::Clarify => {
                if self.alternatives.len() < 2 && self.steps.is_empty() {
                    return Err("clarify offers the readings to choose from".into());
                }
                if !self.steps.is_empty() {
                    check_steps(&self.steps)?;
                }
            }
            Outcome::Unanswerable => {
                if !self.steps.is_empty() || self.saved.is_some() {
                    return Err("an unanswerable question has no steps".into());
                }
                if !self
                    .reason
                    .as_deref()
                    .is_some_and(|reason| short(reason, 300))
                {
                    return Err("unanswerable: say why in at most 300 characters".into());
                }
            }
        }
        if self.alternatives.len() > MAX_ALTERNATIVES
            || self.nearest.len() > MAX_ALTERNATIVES
            || self.subqueries.len() > MAX_SUBQUERIES
            || self.not_modelled.len() > 5
        {
            return Err(format!(
                "at most {MAX_ALTERNATIVES} alternatives and nearest questions, {MAX_SUBQUERIES} subqueries and 5 gaps"
            ));
        }
        for (index, alternative) in self.alternatives.iter().enumerate() {
            if !short(&alternative.interpretation, 300) {
                return Err(format!(
                    "alternatives[{index}]: one sentence of interpretation"
                ));
            }
            check_slots(&alternative.slots)
                .map_err(|problem| format!("alternatives[{index}]: {problem}"))?;
            check_steps(&alternative.steps)
                .map_err(|problem| format!("alternatives[{index}]: {problem}"))?;
        }
        let texts = self
            .nearest
            .iter()
            .chain(&self.subqueries)
            .chain(&self.not_modelled);
        if texts.into_iter().any(|text| !short(text, 200)) {
            return Err("nearest questions, subqueries and gaps are 1 to 200 characters".into());
        }
        Ok(())
    }
}

fn check_slots(slots: &Slots) -> Result<(), String> {
    for day in slots.since.iter().chain(&slots.until) {
        if jiff::civil::Date::strptime("%Y-%m-%d", day).is_err() {
            return Err(format!("slots: {day:?} is not a YYYY-MM-DD day"));
        }
    }
    let names = slots
        .projects
        .iter()
        .chain(&slots.agents)
        .chain(&slots.machines);
    if slots.projects.len() > 8 || slots.agents.len() > 8 || slots.machines.len() > 8 {
        return Err("slots: at most 8 projects, agents and machines".into());
    }
    if names.into_iter().any(|name| !short(name, 200)) {
        return Err("slots: names are 1 to 200 characters".into());
    }
    Ok(())
}

/// Check one list of steps against the ladder and its caps.
pub(super) fn check_steps(steps: &[Step]) -> Result<(), String> {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(format!("a plan has 1 to {MAX_STEPS} steps"));
    }
    let mut rung = 0;
    let mut seen: Vec<(&str, &Method)> = Vec::new();
    for step in steps {
        let id = step.id.as_str();
        if !valid_id(id) {
            return Err(format!(
                "step id {id:?} must be 1 to 32 lowercase letters, digits or underscores, starting with a letter"
            ));
        }
        if seen.iter().any(|(other, _)| *other == id) {
            return Err(format!("step id {id:?} is used twice"));
        }
        if !short(&step.need, 200) || step.proxy.as_ref().is_some_and(|p| !short(p, 300)) {
            return Err(format!(
                "step {id}: need is 1 to 200 characters, proxy at most 300"
            ));
        }
        let this = step.method.rung();
        if this != 5 {
            if this < rung {
                return Err(format!(
                    "step {id} is rung {this} after rung {rung}; list steps cheapest first"
                ));
            }
            rung = this;
        }
        for read in step.method.reads() {
            let Some((_, earlier)) = seen.iter().find(|(other, _)| *other == read) else {
                return Err(format!(
                    "step {id} reads {read:?}, which is not an earlier step"
                ));
            };
            check_reads(id, &step.method, earlier)?;
        }
        check_method(id, &step.method)?;
        seen.push((id, &step.method));
    }
    let count = |rung: u8| steps.iter().filter(|s| s.method.rung() == rung).count();
    if count(4) > 1 || count(3) > 3 {
        return Err(
            "a plan reads chats with a model once and extracts claims at most three times".into(),
        );
    }
    Ok(())
}

fn check_reads(id: &str, method: &Method, earlier: &Method) -> Result<(), String> {
    let fits = match method {
        Method::GroupAndName { .. } => earlier.finds_text(),
        Method::Sequence { .. } => matches!(earlier, Method::Notes { .. } | Method::Facts { .. }),
        // References are items too: a key, the chat and message naming it.
        Method::Extract { .. } => {
            earlier.finds_text()
                || matches!(
                    earlier,
                    Method::GroupAndName { .. }
                        | Method::Sequence { .. }
                        | Method::References { .. }
                )
        }
        _ => earlier.finds_chats(),
    };
    if fits {
        Ok(())
    } else {
        Err(format!(
            "step {id} ({}) cannot read a {} step",
            method.name(),
            earlier.name()
        ))
    }
}

fn check_method(id: &str, method: &Method) -> Result<(), String> {
    let words_ok = |words: &[String]| {
        words.len() <= MAX_WORDS && words.iter().all(|w| (2..=40).contains(&w.chars().count()))
    };
    match method {
        Method::Memory { words }
        | Method::Facts { words, .. }
        | Method::Tally { words, .. }
        | Method::Notes { words, .. }
        | Method::Summaries { words, .. }
        | Method::Topics { words }
        | Method::References { words, .. }
        | Method::ReadSearch { words, .. }
        | Method::Sequence { anchor: words, .. }
            if !words_ok(words) =>
        {
            Err(format!(
                "step {id}: at most {MAX_WORDS} words of 2 to 40 characters each"
            ))
        }
        Method::Facts {
            value: Some(value), ..
        }
        | Method::Tally {
            value: Some(value), ..
        }
        | Method::References {
            reference: Some(value),
            ..
        } if !short(value, 40) => Err(format!("step {id}: a value is 1 to 40 characters")),
        Method::Sequence { anchor, .. } if anchor.is_empty() => Err(format!(
            "step {id}: a sequence names the words of what its steps lead to"
        )),
        Method::FilterChats { of, limit, .. } if of.is_empty() || !(1..=500).contains(limit) => {
            Err(format!(
                "step {id}: filter_chats reads at least one step and keeps 1 to 500 chats"
            ))
        }
        Method::Extract { of, focus } if of.is_empty() || !short(focus, 200) => Err(format!(
            "step {id}: extract reads at least one step, with a focus of 1 to 200 characters"
        )),
        Method::ReadSearch { focus, .. } if !short(focus, 200) => Err(format!(
            "step {id}: say what to extract in 1 to 200 characters"
        )),
        Method::ReadChats { chats, .. } if !(1..=MAX_READ_CHATS).contains(chats) => Err(format!(
            "step {id}: a model reads 1 to {MAX_READ_CHATS} chats"
        )),
        Method::Sql { sql } if !short(sql, MAX_SQL) => {
            Err(format!("step {id}: a SELECT of 1 to {MAX_SQL} characters"))
        }
        Method::Unrecorded { what } if !short(what, 300) => Err(format!(
            "step {id}: say what is not recorded in 1 to 300 characters"
        )),
        Method::Measure(measure) => check_measure(id, measure),
        _ => Ok(()),
    }
}

fn check_measure(id: &str, measure: &Measure) -> Result<(), String> {
    let parts = measure.measures.len() + measure.aggregates.len();
    if parts == 0 || parts > MAX_MEASURE_PARTS {
        return Err(format!(
            "step {id}: a measure has 1 to {MAX_MEASURE_PARTS} measures and aggregates"
        ));
    }
    if measure.group_by.len() > 2 || measure.filters.len() > MAX_MEASURE_PARTS {
        return Err(format!(
            "step {id}: at most 2 groupings and {MAX_MEASURE_PARTS} filters"
        ));
    }
    if !(1..=50).contains(&measure.limit) {
        return Err(format!("step {id}: a measure keeps 1 to 50 rows"));
    }
    let names = measure
        .measures
        .iter()
        .chain(&measure.group_by)
        .chain(measure.aggregates.iter().filter_map(|a| a.field.as_ref()))
        .chain(measure.filters.iter().map(|f| &f.field));
    for name in names {
        if !valid_id(name) {
            return Err(format!(
                "step {id}: {name:?} is not a field or measure name"
            ));
        }
    }
    for aggregate in &measure.aggregates {
        if !valid_id(&aggregate.alias) {
            return Err(format!(
                "step {id}: alias {:?} is not a name",
                aggregate.alias
            ));
        }
        if aggregate.field.is_none() && aggregate.op != AggregateOp::Count {
            return Err(format!("step {id}: only count takes no field"));
        }
    }
    for filter in &measure.filters {
        if filter.values.is_empty()
            || filter.values.len() > 32
            || filter.values.iter().any(|value| !short(value, 120))
        {
            return Err(format!(
                "step {id}: a filter keeps 1 to 32 values of 1 to 120 characters"
            ));
        }
    }
    Ok(())
}

fn short(text: &str, most: usize) -> bool {
    let count = text.trim().chars().count();
    (1..=most).contains(&count)
}

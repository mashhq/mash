//! The checks a plan passes before anything runs: the ladder's order, the
//! steps it may read, the fixed lookups' words and the caps.
use super::plan::{
    AggregateOp, MAX_READ_CHATS, MAX_STEPS, MAX_WORDS, Measure, Method, Plan, valid_id,
};
use crate::AppError;

/// Measures, aggregates, groupings and filters of one measure step.
const MAX_MEASURE_PARTS: usize = 4;

impl Plan {
    /// Check the plan against the ladder and its caps; the measure steps'
    /// fields are checked again by the service when they compile.
    pub fn validate(&self) -> Result<(), AppError> {
        let fail = |message: String| Err(AppError::usage(format!("question plan: {message}")));
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            return fail(format!("a plan has 1 to {MAX_STEPS} steps"));
        }
        let mut rung = 0;
        let mut seen: Vec<(&str, &Method)> = Vec::new();
        for step in &self.steps {
            let id = step.id.as_str();
            if !valid_id(id) {
                return fail(format!(
                    "step id {id:?} must be 1 to 32 lowercase letters, digits or underscores, starting with a letter"
                ));
            }
            if seen.iter().any(|(other, _)| *other == id) {
                return fail(format!("step id {id:?} is used twice"));
            }
            if !short(&step.need, 200) || step.proxy.as_ref().is_some_and(|p| !short(p, 300)) {
                return fail(format!(
                    "step {id}: need is 1 to 200 characters, proxy at most 300"
                ));
            }
            let this = step.method.rung();
            if this != 5 {
                if this < rung {
                    return fail(format!(
                        "step {id} is rung {this} after rung {rung}; list steps cheapest first"
                    ));
                }
                rung = this;
            }
            for read in step.method.reads() {
                let Some((_, earlier)) = seen.iter().find(|(other, _)| *other == read) else {
                    return fail(format!(
                        "step {id} reads {read:?}, which is not an earlier step"
                    ));
                };
                check_reads(id, &step.method, earlier).or_else(fail)?;
            }
            check_method(id, &step.method).or_else(fail)?;
            seen.push((id, &step.method));
        }
        let count = |name: &str| {
            self.steps
                .iter()
                .filter(|s| s.method.name() == name)
                .count()
        };
        if count("read_chats") > 1 || count("read") > 2 {
            return fail(
                "a plan reads chats with a model once and its findings at most twice".into(),
            );
        }
        Ok(())
    }
}

fn check_reads(id: &str, method: &Method, earlier: &Method) -> Result<(), String> {
    let fits = match method {
        Method::Group { .. } => earlier.finds_text() || matches!(earlier, Method::Topics { .. }),
        Method::Sequence { .. } => matches!(earlier, Method::Notes { .. } | Method::Facts { .. }),
        Method::Read { .. } => !matches!(earlier, Method::Unrecorded { .. }),
        _ => earlier.finds_text(),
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
        | Method::Notes { words, .. }
        | Method::Summaries { words, .. }
        | Method::Topics { words }
        | Method::Sequence { anchor: words, .. }
            if !words_ok(words) =>
        {
            Err(format!(
                "step {id}: at most {MAX_WORDS} words of 2 to 40 characters each"
            ))
        }
        Method::Facts {
            value: Some(value), ..
        } if !short(value, 40) => Err(format!("step {id}: a value is 1 to 40 characters")),
        Method::Sequence { anchor, .. } if anchor.is_empty() => Err(format!(
            "step {id}: a sequence names the words of what its steps lead to"
        )),
        Method::Read { of } if of.is_empty() => {
            Err(format!("step {id}: read names the steps it reads"))
        }
        Method::ReadChats { chats, .. } if !(1..=MAX_READ_CHATS).contains(chats) => Err(format!(
            "step {id}: a model reads 1 to {MAX_READ_CHATS} chats"
        )),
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

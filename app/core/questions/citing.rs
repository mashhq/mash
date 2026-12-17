//! What a written answer's parts may cite, checked: every handle names an
//! item (`e12`) or a figure (`f3`) the steps found, a claim stands for the
//! items it was extracted from, and every number is a cited figure's value
//! or in cited words. A model that cites a step by its name is read as
//! citing that step's few items or figures when there are at most
//! [`STEP_HANDLES`] of them, so the citation stays specific; otherwise the
//! correction names the step's own handles and every handle it may use.
use super::answer::{Citation, Figure, Item, Part, StepResult};
use serde::Deserialize;

pub(super) mod streaming;

#[cfg(test)]
pub(super) mod tests;

/// The most items, or figures, a step's name may stand for.
const STEP_HANDLES: usize = 3;
/// Handles a correction lists.
const LISTED: usize = 80;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    /// Up to eight parts of the answer; none when the evidence holds
    /// nothing to answer from, which `unrecorded` then says.
    #[schemars(length(max = 8))]
    parts: Vec<DraftPart>,
    /// What the question needs that the evidence does not hold.
    #[schemars(length(max = 5))]
    unrecorded: Vec<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct DraftPart {
    #[schemars(length(min = 1, max = 700))]
    text: String,
    /// Handles of the items it rests on, such as e12.
    cites: Vec<String>,
    /// Handles of the figures its numbers come from, such as f3.
    figures: Vec<String>,
}

/// What one cited handle stands for.
enum Cited<'a> {
    Items(u8, Vec<&'a Item>),
    Figures(u8, Vec<&'a Figure>),
    /// A step's name standing for more than it may: its own handles.
    Step(Vec<&'a str>),
    Unknown,
}

fn find<'a>(steps: &'a [StepResult], handle: &str) -> Cited<'a> {
    let exact = find_exact(steps, handle);
    if !matches!(exact, Cited::Unknown) {
        return exact;
    }
    if let Some(normalized) = canonical(handle)
        && steps.iter().any(|step| {
            step.items.iter().any(|item| item.handle == normalized)
                || step
                    .figures
                    .iter()
                    .any(|figure| figure.handle == normalized)
        })
    {
        return find_exact(steps, &normalized);
    }
    Cited::Unknown
}

/// Repair only presentation around a single evidence handle. Callers must
/// still find that exact handle in the evidence supplied to this request.
/// Never infer a number, a missing handle, or a step name from prose.
pub(super) fn canonical(handle: &str) -> Option<String> {
    let mut value = handle.trim();
    for (open, close) in [('`', '`'), ('[', ']')] {
        if let Some(inner) = value.strip_prefix(open).and_then(|v| v.strip_suffix(close)) {
            value = inner.trim();
        }
    }
    let mut characters = value.chars();
    let first = characters.next()?.to_ascii_lowercase();
    let rest = characters.as_str();
    if matches!(first, 'e' | 'f') && !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
        Some(format!("{first}{rest}"))
    } else {
        None
    }
}

fn find_exact<'a>(steps: &'a [StepResult], handle: &str) -> Cited<'a> {
    for step in steps {
        if let Some(item) = step.items.iter().find(|item| item.handle == handle) {
            return Cited::Items(step.rung, vec![item]);
        }
        if let Some(figure) = step.figures.iter().find(|figure| figure.handle == handle) {
            return Cited::Figures(step.rung, vec![figure]);
        }
    }
    let Some(step) = steps.iter().find(|step| step.id == handle) else {
        return Cited::Unknown;
    };
    if (1..=STEP_HANDLES).contains(&step.items.len()) {
        return Cited::Items(step.rung, step.items.iter().collect());
    }
    if step.items.is_empty() && (1..=STEP_HANDLES).contains(&step.figures.len()) {
        return Cited::Figures(step.rung, step.figures.iter().collect());
    }
    Cited::Step(
        step.items
            .iter()
            .map(|item| item.handle.as_str())
            .chain(step.figures.iter().map(|figure| figure.handle.as_str()))
            .take(12)
            .collect(),
    )
}

/// The handles a part may cite, for a correction: the items and figures
/// given, the first [`LISTED`] of them.
fn listed(steps: &[StepResult]) -> String {
    let items: Vec<&str> = steps
        .iter()
        .flat_map(|step| step.items.iter().map(|item| item.handle.as_str()))
        .collect();
    let figures: Vec<&str> = steps
        .iter()
        .flat_map(|step| step.figures.iter().map(|figure| figure.handle.as_str()))
        .collect();
    let names = |handles: &[&str]| {
        if handles.is_empty() {
            "none".to_owned()
        } else {
            handles
                .iter()
                .take(LISTED)
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    format!(
        "Cite only these handles; a step's name is not one. Items: {}. Figures: {}. When the evidence does not hold something, put it in unrecorded instead of a part.",
        names(&items),
        names(&figures)
    )
}

/// The draft's parts with their citations resolved, or what is wrong.
#[expect(
    clippy::too_many_lines,
    reason = "Collect all draft field errors for one correction."
)]
pub(super) fn check(
    draft: Draft,
    question: &str,
    steps: &[StepResult],
) -> Result<(Vec<Part>, Vec<String>), String> {
    let mut problems = Vec::new();
    if draft.parts.len() > 8 || draft.unrecorded.len() > 5 {
        problems.push("at most eight parts and five unrecorded points".into());
    }
    // Whether the correction should list the handles a part may cite.
    let mut handles_wrong = false;
    let item = |handle: &str| {
        steps
            .iter()
            .find_map(|step| step.items.iter().find(|i| i.handle == handle))
    };
    let unrecorded: Vec<String> = draft
        .unrecorded
        .into_iter()
        .filter(|said| !said.trim().is_empty())
        .collect();
    if draft.parts.is_empty() && unrecorded.is_empty() {
        problems
            .push("parts: write at least one part, or say in unrecorded what is missing".into());
    }
    let mut parts = Vec::new();
    for (index, part) in draft.parts.into_iter().enumerate() {
        let at = format!("parts[{index}]");
        if part.text.trim().is_empty() || part.text.chars().count() > 700 {
            problems.push(format!("{at}.text: 1 to 700 characters"));
        }
        let mut rung = 0;
        let mut citations = Vec::new();
        let mut figures: Vec<&Figure> = Vec::new();
        let mut words = vec![question.to_owned()];
        for handle in part.cites.iter().chain(&part.figures) {
            match find(steps, handle) {
                Cited::Items(step_rung, found) => {
                    rung = rung.max(step_rung);
                    for found in found {
                        words.push(found.text.clone());
                        words.extend(found.quote.clone());
                        // A claim stands for the items it was extracted
                        // from; one read from chat lines no step keeps
                        // stands for itself, holding its first line's place.
                        let mut sources: Vec<&Item> =
                            found.cites.iter().filter_map(|cited| item(cited)).collect();
                        if sources.is_empty() {
                            sources.push(found);
                        }
                        for source in sources {
                            words.push(source.text.clone());
                            citations.push(cite(source));
                        }
                    }
                }
                Cited::Figures(step_rung, found) => {
                    rung = rung.max(step_rung);
                    figures.extend(found);
                }
                Cited::Step(own) => {
                    handles_wrong = true;
                    let own = if own.is_empty() {
                        "it found nothing to cite".to_owned()
                    } else {
                        format!("cite its handles ({})", own.join(", "))
                    };
                    problems.push(format!("{at}: {handle} is a step, not a handle; {own}"));
                }
                Cited::Unknown => {
                    handles_wrong = true;
                    problems.push(format!("{at}: {handle} is no item or figure"));
                }
            }
        }
        if part.cites.is_empty() && part.figures.is_empty() {
            handles_wrong = true;
            problems.push(format!("{at}: cite at least one item or figure"));
        }
        let values: Vec<f64> = figures.iter().map(|figure| figure.value).collect();
        words.extend(figures.iter().map(|figure| figure.label.clone()));
        for number in numbers(&part.text) {
            if !values.iter().any(|value| matches(&number, *value))
                && !words.iter().any(|said| said.contains(&number))
            {
                problems.push(format!(
                    "{at}.text: {number} is not the value of a figure it cites; give figures' values as they are and compute nothing"
                ));
            }
        }
        citations.dedup();
        let mut cited_figures: Vec<String> = figures.iter().map(|f| f.handle.clone()).collect();
        cited_figures.dedup();
        parts.push(Part {
            text: part.text,
            citations,
            figures: cited_figures,
            rung,
        });
    }
    if unrecorded.iter().any(|said| said.chars().count() > 300) {
        problems.push("unrecorded: each at most 300 characters".into());
    }
    if handles_wrong {
        problems.push(listed(steps));
    }
    if problems.is_empty() {
        Ok((parts, unrecorded))
    } else {
        Err(problems.join("\n"))
    }
}

fn cite(item: &Item) -> Citation {
    Citation {
        source_id: item.source_id.clone(),
        node: item.node.clone(),
        chat_id: item.chat_id.clone(),
        message_id: item.message_id.clone(),
        record_id: item.record_id.clone(),
        quote: item.quote.clone(),
    }
}

/// The numbers written in `text`: runs of digits, with a decimal point or
/// thousands separators inside. Digits within a word (`e12`, `v4`, `md5`)
/// are part of a name, not a number.
pub(super) fn numbers(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut current = String::new();
    let mut in_word = false;
    let characters: Vec<char> = text.chars().collect();
    for (index, &character) in characters.iter().enumerate() {
        let inside = matches!(character, '.' | ',')
            && !current.is_empty()
            && characters.get(index + 1).is_some_and(char::is_ascii_digit);
        if character.is_ascii_digit() || inside {
            if !in_word {
                current.push(character);
            }
            continue;
        }
        if !current.is_empty() {
            found.push(std::mem::take(&mut current));
        }
        in_word = character.is_alphabetic() || (in_word && character == '_');
    }
    if !current.is_empty() {
        found.push(current);
    }
    found
}

/// Whether `written` is `value` rounded to the precision written.
fn matches(written: &str, value: f64) -> bool {
    let plain = written.replace(',', "");
    let Ok(number) = plain.parse::<f64>() else {
        return false;
    };
    let decimals = plain.split_once('.').map_or(0, |(_, after)| after.len());
    let step = 10f64.powi(-i32::try_from(decimals).unwrap_or(0));
    (number - value).abs() <= step / 2.0 + 1e-9
}

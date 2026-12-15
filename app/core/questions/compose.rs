//! Rungs 3 and 4 with a model: the configured model reads what the steps
//! found (and, when approved, the chats' own lines) and writes the answer
//! in parts, each citing the items and figures it rests on. Mash checks
//! every handle, keeps every number to a cited figure or cited words, and
//! allows one correction; output is untrusted text.
use super::answer::{Citation, Figure, Item, Part, Spend, StepResult};
use super::plan::{Method, Plan};
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Items of a step that is not read in full, sent for citing.
const SAMPLE_ITEMS: usize = 40;
/// Items sent in all.
const MAX_ITEMS: usize = 900;

pub(super) const INSTRUCTIONS: &str = "You answer a person's question about their own history of work with AI coding agents. \
Mash has already gathered the evidence in steps, cheapest first: saved memory, counts and lookups over stored notes, \
grouping, and, when the person approved it, lines of the chats themselves. Answer only from this evidence. \
Write a few short parts, each a sentence or two. Every part cites the items (handles like e12) or figures \
(handles like f3) it rests on; a claim about the person's tendencies cites the messages that show it. Use a number \
only when it is the value of a figure the part cites, as given; never compute a new number, percentage or total. \
When a step measured a proxy, say so in the part that uses it. When the evidence does not answer part of the \
question, say what is missing in `unrecorded` rather than guessing. Describe; do not judge, score or compare the person.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Draft {
    /// One to eight parts of the answer.
    #[schemars(length(min = 1, max = 8))]
    parts: Vec<DraftPart>,
    /// What the question needs that the evidence does not hold.
    #[schemars(length(max = 5))]
    unrecorded: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DraftPart {
    #[schemars(length(min = 1, max = 700))]
    text: String,
    /// Handles of the items it rests on.
    cites: Vec<String>,
    /// Handles of the figures its numbers come from.
    figures: Vec<String>,
}

/// The evidence as the model reads it.
#[derive(Serialize)]
pub(super) struct Evidence<'a> {
    question: &'a str,
    steps: Vec<Shown<'a>>,
    unrecorded: &'a [String],
}

#[derive(Serialize)]
struct Shown<'a> {
    id: &'a str,
    method: &'a str,
    rung: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxy: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failed: Option<&'a str>,
    figures: &'a [Figure],
    #[serde(skip_serializing_if = "Vec::is_empty")]
    groups: Vec<(&'a str, &'a [String])>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    patterns: Vec<(&'a [String], &'a [String])>,
    items: Vec<BTreeMap<&'static str, &'a str>>,
}

/// What a model is given; `read` names the steps it reads in full.
pub(super) fn evidence<'a>(
    question: &'a str,
    steps: &'a [StepResult],
    read: &[String],
    unrecorded: &'a [String],
) -> Evidence<'a> {
    let mut left = MAX_ITEMS;
    let shown = steps
        .iter()
        .map(|step| {
            let whole = read.contains(&step.id) || step.method == "read_chats";
            let take = if whole { left } else { SAMPLE_ITEMS.min(left) };
            let items: Vec<_> = step.items.iter().take(take).map(item_fields).collect();
            left -= items.len();
            Shown {
                id: &step.id,
                method: &step.method,
                rung: step.rung,
                proxy: step.proxy.as_deref(),
                failed: step
                    .reason
                    .as_deref()
                    .filter(|_| step.state == super::answer::StepState::Failed),
                figures: &step.figures,
                groups: step
                    .groups
                    .iter()
                    .map(|g| (g.label.as_str(), g.items.as_slice()))
                    .collect(),
                patterns: step
                    .patterns
                    .iter()
                    .map(|p| (p.steps.as_slice(), p.example.as_slice()))
                    .collect(),
                items,
            }
        })
        .collect();
    Evidence {
        question,
        steps: shown,
        unrecorded,
    }
}

fn item_fields(item: &Item) -> BTreeMap<&'static str, &str> {
    let mut fields = BTreeMap::from([
        ("handle", item.handle.as_str()),
        ("kind", item.kind.as_str()),
        ("text", item.text.as_str()),
    ]);
    if let Some(value) = &item.value {
        fields.insert("value", value);
    }
    if let Some(quote) = &item.quote {
        fields.insert("quote", quote);
    }
    if let Some(state) = &item.state {
        fields.insert("state", state);
    }
    fields
}

/// The draft's parts with their citations resolved, or what is wrong.
pub(super) fn check(
    draft: Draft,
    question: &str,
    steps: &[StepResult],
) -> Result<(Vec<Part>, Vec<String>), String> {
    let mut problems = Vec::new();
    let item = |handle: &str| {
        steps.iter().find_map(|step| {
            step.items
                .iter()
                .find(|i| i.handle == handle)
                .map(|i| (step.rung, i))
        })
    };
    let figure = |handle: &str| {
        steps.iter().find_map(|step| {
            step.figures
                .iter()
                .find(|f| f.handle == handle)
                .map(|f| (step.rung, f))
        })
    };
    let mut parts = Vec::new();
    for (index, part) in draft.parts.into_iter().enumerate() {
        let at = format!("parts[{index}]");
        if part.text.trim().is_empty() || part.text.chars().count() > 700 {
            problems.push(format!("{at}.text: 1 to 700 characters"));
        }
        if part.cites.is_empty() && part.figures.is_empty() {
            problems.push(format!("{at}: cite at least one item or figure"));
        }
        let mut rung = 0;
        let mut citations = Vec::new();
        let mut words = vec![question.to_owned()];
        for handle in &part.cites {
            match item(handle) {
                Some((step_rung, found)) => {
                    rung = rung.max(step_rung);
                    words.push(found.text.clone());
                    words.extend(found.quote.clone());
                    citations.push(Citation {
                        source_id: found.source_id.clone(),
                        node: found.node.clone(),
                        chat_id: found.chat_id.clone(),
                        message_id: found.message_id.clone(),
                        record_id: found.record_id.clone(),
                        quote: found.quote.clone(),
                    });
                }
                None => problems.push(format!("{at}.cites: {handle} is no item")),
            }
        }
        let mut values = Vec::new();
        for handle in &part.figures {
            match figure(handle) {
                Some((step_rung, found)) => {
                    rung = rung.max(step_rung);
                    values.push(found.value);
                    words.push(found.label.clone());
                }
                None => problems.push(format!("{at}.figures: {handle} is no figure")),
            }
        }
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
        parts.push(Part {
            text: part.text,
            citations,
            figures: part.figures,
            rung,
        });
    }
    let unrecorded: Vec<String> = draft
        .unrecorded
        .into_iter()
        .filter(|said| !said.trim().is_empty())
        .collect();
    if unrecorded.iter().any(|said| said.chars().count() > 300) {
        problems.push("unrecorded: each at most 300 characters".into());
    }
    if problems.is_empty() {
        Ok((parts, unrecorded))
    } else {
        Err(problems.join("\n"))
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

/// Have the model read the evidence and write the answer, checked.
pub(super) async fn write(
    model: &super::Model,
    question: &str,
    plan: &Plan,
    ran: &mut super::run::Ran,
    spend: &mut Spend,
) -> Result<Vec<Part>, AppError> {
    let read: Vec<String> = plan
        .steps
        .iter()
        .flat_map(|step| match &step.method {
            Method::Read { of } => of.clone(),
            _ => Vec::new(),
        })
        .collect();
    let input = serde_json::to_string(&evidence(question, &ran.steps, &read, &ran.unrecorded))
        .map_err(|_| AppError::internal("encode the question's evidence"))?;
    let limits = crate::model::Limits {
        max_tokens: super::reading::REPLY_TOKENS,
        timeout: std::time::Duration::from_secs(150),
        max_request: 1024 * 1024,
        max_response: 1024 * 1024,
    };
    let steps = &ran.steps;
    let written = crate::model::exchange(
        &model.endpoint(),
        limits,
        (INSTRUCTIONS, crate::model::schema::strict_for::<Draft>()),
        input,
        |draft| check(draft, question, steps),
    )
    .await?;
    spend.input_tokens += written.input_tokens.unwrap_or(0);
    spend.output_tokens += written.output_tokens.unwrap_or(0);
    spend.requests += written.requests;
    let (parts, unrecorded) = written.outcome.map_err(AppError::configuration)?;
    ran.unrecorded.extend(unrecorded);
    Ok(parts)
}

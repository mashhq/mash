//! The reduce: one request in which the stronger configured model writes
//! the answer in parts from what the steps found, each part citing the
//! items, claims and figures it rests on. When steps extracted claims, the
//! reduce sees the claims and the counts only, and may only combine them.
//! Mash checks every handle, resolves a claim to the messages it cites,
//! keeps every number to a cited figure or cited words, and allows one
//! correction; output is untrusted text.
use super::answer::{Citation, Figure, Item, Part, StepResult};
use super::estimate::Tokens;
use super::purse::{CHARACTERS_PER_TOKEN, Phase, tokens};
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
When a step measured a proxy, say so in the part that uses it. When claims (kind claim) are given, combine only \
those claims and the figures: add nothing no claim states. What a chapter search found shows that something happened \
in at least that many chats, never how often. When the evidence does not answer part of the question, say what is \
missing in `unrecorded` rather than guessing. Describe; do not judge, score or compare the person.";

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
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    groups: Vec<(&'a str, &'a [String])>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    patterns: Vec<(&'a [String], &'a [String])>,
    items: Vec<BTreeMap<&'static str, &'a str>>,
}

/// Whether steps extracted claims, which the reduce then reads alone.
fn claimed(steps: &[StepResult]) -> bool {
    steps
        .iter()
        .any(|step| step.items.iter().any(|item| item.kind == "claim"))
}

/// What a model is given: the claims and counts when steps extracted
/// claims, else a sample of each step's items with its counts.
pub(super) fn evidence<'a>(
    question: &'a str,
    steps: &'a [StepResult],
    unrecorded: &'a [String],
) -> Evidence<'a> {
    let mut left = MAX_ITEMS;
    let claims_only = claimed(steps);
    let shown = steps
        .iter()
        .map(|step| {
            let take = if claims_only {
                if step.items.iter().any(|item| item.kind == "claim") {
                    left
                } else {
                    0
                }
            } else {
                SAMPLE_ITEMS.min(left)
            };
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
                search: step.search.as_ref().map(super::search::line),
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
                    // A claim stands for the items it was extracted from.
                    let sources: Vec<&Item> = if found.cites.is_empty() {
                        vec![found]
                    } else {
                        found
                            .cites
                            .iter()
                            .filter_map(|cited| item(cited).map(|(_, source)| source))
                            .collect()
                    };
                    for source in sources {
                        words.push(source.text.clone());
                        citations.push(cite(source));
                    }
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

/// Reply tokens the reduce is allowed.
const REPLY: u32 = 6_000;
/// Instructions, schema and framing, in characters.
const OVERHEAD: usize = 8_000;

/// The most the reduce over `steps` can take, in tokens.
pub(super) fn price(steps: &[StepResult]) -> u64 {
    tokens(OVERHEAD + shown(steps).max(40_000), REPLY) * 2
}

/// What the reduce over `steps` likely takes, with a reply `reply` tokens
/// long; and at most, a correction included.
pub(super) fn estimate(steps: &[StepResult], reply: u64) -> (Tokens, Tokens) {
    let input = (OVERHEAD + shown(steps)) as u64 / CHARACTERS_PER_TOKEN;
    let most = (OVERHEAD + shown(steps).max(40_000)) as u64 / CHARACTERS_PER_TOKEN;
    let mut likely = Tokens::default();
    likely.add(input, reply.min(u64::from(REPLY)));
    let mut largest = Tokens::default();
    largest.add(most * 2, u64::from(REPLY) * 2);
    (likely, largest)
}

/// Characters of evidence the reduce is shown of `steps`.
fn shown(steps: &[StepResult]) -> usize {
    steps
        .iter()
        .flat_map(|step| step.items.iter().take(SAMPLE_ITEMS))
        .map(|item| {
            item.text.chars().count()
                + item.quote.as_ref().map_or(0, |quote| quote.chars().count())
                + 60
        })
        .chain(
            steps
                .iter()
                .flat_map(|step| &step.figures)
                .map(|figure| figure.label.len() + 60),
        )
        .sum()
}

/// Have the stronger model read the evidence and write the answer,
/// reserved against the purse, checked, and corrected once.
pub(super) async fn write(
    run: &mut super::run::Run<'_>,
    question: &str,
    ran: &mut super::steps::Ran,
) -> Result<Vec<Part>, AppError> {
    let Some(model) = run.model else {
        return Ok(Vec::new());
    };
    let input = serde_json::to_string(&evidence(question, &ran.steps, &ran.unrecorded))
        .map_err(|_| AppError::internal("encode the question's evidence"))?;
    let likely = (input.len() + OVERHEAD) as u64 / CHARACTERS_PER_TOKEN
        + run
            .calibration
            .reply(super::estimate::REDUCE_REPLY)
            .min(u64::from(REPLY));
    if !run.purse.admits(likely, true) {
        // Stopped at the estimate plus the margin: the steps' findings
        // stand without a written answer.
        return Ok(Vec::new());
    }
    let reserved = tokens(input.len() + OVERHEAD, REPLY) * 2;
    if !run.purse.reserve(Phase::Reduce, reserved) {
        return Err(AppError::configuration(
            "The answer would pass the approved budget; nothing more was sent.",
        ));
    }
    let limits = crate::model::Limits {
        max_tokens: REPLY,
        timeout: std::time::Duration::from_secs(150),
        max_request: 1024 * 1024,
        max_response: 1024 * 1024,
    };
    let steps = &ran.steps;
    let written = crate::model::exchange(
        &model.strong_endpoint(),
        limits,
        (INSTRUCTIONS, crate::model::schema::strict_for::<Draft>()),
        input,
        |draft| check(draft, question, steps),
    )
    .await;
    let written = match written {
        Ok(written) => written,
        Err(failed) => {
            run.purse.settle(Phase::Reduce, reserved, None, None, 1);
            return Err(failed.error);
        }
    };
    run.purse.settle(
        Phase::Reduce,
        reserved,
        written.input_tokens,
        written.output_tokens,
        written.requests,
    );
    let (parts, unrecorded) = written.outcome.map_err(AppError::configuration)?;
    ran.unrecorded.extend(unrecorded);
    Ok(parts)
}

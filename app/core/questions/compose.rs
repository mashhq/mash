//! The reduce: one request in which the stronger configured model writes
//! the answer in parts from what the steps found, each part citing the
//! items, claims and figures it rests on. When steps extracted claims, the
//! reduce sees the claims and the counts only, and may only combine them.
//! Mash checks every handle (`citing`), resolves a claim to the messages
//! it cites, keeps every number to a cited figure or cited words, and
//! allows one correction; output is untrusted text. When the steps found
//! nothing to cite, no model is asked.
use super::answer::{Figure, Item, Part, StepResult, StepState};
use super::citing::{self, Draft};
use super::estimate::Tokens;
use super::purse::{CHARACTERS_PER_TOKEN, Phase, tokens};
use crate::AppError;
use serde::Serialize;
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

/// Items of a step that is not read in full, sent for citing.
pub(super) const SAMPLE_ITEMS: usize = 40;
/// Items sent in all.
const MAX_ITEMS: usize = 900;

pub(super) const INSTRUCTIONS: &str = "You answer a person's question about their own history of work with AI coding agents. \
Mash has already gathered the evidence in steps, cheapest first: saved memory, counts and lookups over stored notes, \
grouping, and, when the person approved it, lines of the chats themselves. Answer only from this evidence. \
Write a few short parts, each a sentence or two. Every part cites the handles it rests on: items by their `handle` \
(e12) in `cites`, figures by their `handle` (f3) in `figures`. Cite only handles that appear in the evidence; a \
step's `step` name (such as \"friction\" or \"saved\") is never a handle. A claim about the person's tendencies \
cites the messages that show it. Use a number only when it is the value of a figure the part cites, as given; never \
compute a new number, percentage or total. When a step measured a proxy, say so in the part that uses it. When \
claims (kind claim) are given, combine only those claims and the figures: add nothing no claim states. What a \
chapter search found shows that something happened in at least that many chats, never how often. When the \
evidence does not answer part of the question, say what is missing in `unrecorded` rather than guessing; when it \
holds nothing at all for the question, write no parts. The scope and time_zone describe the enforced lookup \
bounds. Step state, available_items, omitted_items, chats and truncated describe retrieval, not population \
measurements to cite. Omitted items were deliberately left out of this prompt: an empty items array does not \
mean a lookup found nothing when available_items is positive. Describe; do not judge, score or compare the person.";

#[derive(Serialize)]
struct ScopedEvidence<'a> {
    scope: &'a crate::analytics::QueryScope,
    time_zone: &'a str,
    #[serde(flatten)]
    evidence: Evidence<'a>,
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
    /// The step's name, which is not a handle to cite.
    step: &'a str,
    method: &'a str,
    rung: u8,
    state: StepState,
    available_items: usize,
    omitted_items: usize,
    chats: u64,
    truncated: bool,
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
            let items: Vec<_> = step
                .items
                .iter()
                .filter(|item| !claims_only || item.kind == "claim")
                .take(take)
                .map(item_fields)
                .collect();
            left -= items.len();
            Shown {
                step: &step.id,
                method: &step.method,
                rung: step.rung,
                state: step.state,
                available_items: step.items.len(),
                omitted_items: step.items.len() - items.len(),
                chats: step.chats,
                truncated: step.truncated,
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

/// Said when the steps found nothing a part could cite.
pub(super) const NOTHING_FOUND: &str =
    "The steps found nothing in this scope to answer from, so no answer was written.";

/// Whether any step found an item or a figure a part could cite.
pub(super) fn citable(steps: &[StepResult]) -> bool {
    steps
        .iter()
        .any(|step| !step.items.is_empty() || !step.figures.is_empty())
}

/// Reply tokens the reduce is allowed.
pub(super) const REPLY: u32 = 6_000;
/// Instructions, schema and framing, in characters.
pub(super) const OVERHEAD: usize = 8_000;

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
    if !citable(&ran.steps) {
        ran.unrecorded.push(NOTHING_FOUND.into());
        return Ok(Vec::new());
    }
    let Some(_slot) = run.model_slot().await else {
        return Ok(Vec::new());
    };
    let input = serde_json::to_string(&ScopedEvidence {
        scope: &run.scope,
        time_zone: &run.time_zone,
        evidence: evidence(question, &ran.steps, &ran.unrecorded),
    })
    .map_err(|_| AppError::internal("encode the question's evidence"))?;
    let likely = (input.len() + OVERHEAD) as u64 / CHARACTERS_PER_TOKEN
        + run
            .calibration
            .reply(super::estimate::REDUCE_REPLY)
            .min(u64::from(REPLY));
    let Some(_reservation) = run.purse.reserve(likely, true) else {
        // Stopped at the estimate plus the margin: the steps' findings
        // stand without a written answer.
        return Ok(Vec::new());
    };
    let over_budget = || {
        AppError::configuration("The answer would pass the approved budget; nothing more was sent.")
    };
    if !run
        .purse
        .has_room(Phase::Reduce, tokens(input.len() + OVERHEAD, REPLY) * 2)
    {
        return Err(over_budget());
    }
    let limits = crate::model::Limits {
        max_tokens: REPLY,
        timeout: std::time::Duration::from_secs(150),
        max_request: 1024 * 1024,
        max_response: 1024 * 1024,
    };
    let steps = &ran.steps;
    let endpoint = model.reading_endpoint(run.reasons);
    let prompt = (INSTRUCTIONS, crate::model::schema::strict_for::<Draft>());
    let check = |draft: Draft| citing::check(draft, question, steps);
    let meter = Some(run.purse.meter(Phase::Reduce));
    let written = if run.progress.enabled() {
        let mut reading = citing::streaming::Reading::new(question, steps, &run.progress);
        crate::model::exchange_with_progress(
            &endpoint,
            limits,
            prompt,
            input,
            check,
            meter,
            &mut |delta| reading.observe(delta),
        )
        .await
    } else {
        crate::model::exchange(&endpoint, limits, prompt, input, check, meter).await
    };
    let written = match written {
        Ok(written) => written,
        Err(failed) if super::purse::unsent(&failed) => return Err(over_budget()),
        Err(failed) => return Err(failed.error),
    };
    let (parts, unrecorded) = written.outcome.map_err(AppError::configuration)?;
    ran.unrecorded.extend(unrecorded);
    Ok(parts)
}

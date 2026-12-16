//! The one header every surface shows for an answer: how the question was
//! read, how each piece was made (cheapest first, proxies marked), what
//! the notes cover, what the model requests cost, and the saved method
//! that ran. The dashboard draws it; Mashy and agents get it as text.
use super::answer::{Answer, Header, HeaderState, Piece, SavedMatch, Spend, StepResult, StepState};
use super::plan::{Outcome, Plan};
use crate::analytics::FieldCoverage;
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// Who reads the findings, and whether they have yet.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reading {
    /// The model wrote the answer.
    Written,
    /// The model will, once reading chats is approved.
    Pending,
    /// The calling agent reads them.
    Caller,
}

pub(super) fn header(
    plan: &Plan,
    steps: &[StepResult],
    reading: Reading,
    coverage: &[FieldCoverage],
    spend: &Spend,
    saved: Option<SavedMatch>,
) -> Header {
    let state = match plan.outcome {
        Outcome::Unanswerable => HeaderState::Unanswerable,
        Outcome::Clarify if steps.is_empty() => HeaderState::Clarify,
        _ if reading == Reading::Pending => HeaderState::Waiting,
        _ => HeaderState::Answered,
    };
    let mut pieces = pieces(steps, reading);
    if let Some(saved) = &saved {
        pieces.insert(
            0,
            Piece {
                rung: 0,
                label: format!(
                    "Saved method ({}), run now",
                    saved.saved_at.get(..10).unwrap_or(&saved.saved_at)
                ),
                chats: 0,
                proxy: false,
            },
        );
    }
    Header {
        interpretation: plan.interpretation.clone(),
        state,
        pieces,
        coverage: covered(coverage),
        cost: cost(spend),
        estimate: None,
        saved,
        not_modelled: plan.not_modelled.clone(),
    }
}

/// One piece per rung the answer rests on, cheapest first.
pub(super) fn pieces(steps: &[StepResult], reading: Reading) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for rung in 0..=5u8 {
        let done: Vec<&StepResult> = steps
            .iter()
            .filter(|step| {
                step.rung == rung
                    && step.state != StepState::Failed
                    && step.state != StepState::Skipped
            })
            .collect();
        if done.is_empty() {
            continue;
        }
        let chats = distinct(done.iter().flat_map(|step| &step.items));
        let proxy = done.iter().any(|step| step.proxy.is_some());
        let items: usize = done.iter().map(|step| step.items.len()).sum();
        let has = |method: &str| done.iter().any(|step| step.method == method);
        let labels: Vec<String> = match rung {
            0 => vec![format!(
                "From {}",
                counted(items as u64, "saved memory record")
            )],
            1 => {
                let mut labels = Vec::new();
                if has("measure") || has("tally") || has("topics") || has("references") {
                    labels.push("Counted from history".to_owned());
                }
                if has("sql") {
                    labels.push("Counted by SQL a model wrote (shown)".to_owned());
                }
                if has("facts") || has("notes") || has("summaries") {
                    labels.push(format!(
                        "From notes a model wrote earlier of {}",
                        counted(chats, "chat")
                    ));
                }
                labels
            }
            2 => vec![format!("Clustered from {}", counted(chats, "chat"))],
            3 => vec![match reading {
                Reading::Written => format!(
                    "A model's reading of {}",
                    counted(input_items(steps, &done) as u64, "note")
                ),
                Reading::Pending => "A model will read the notes once you approve".to_owned(),
                Reading::Caller => format!(
                    "{} for you to read",
                    counted(input_items(steps, &done) as u64, "note")
                ),
            }],
            4 => done
                .iter()
                .map(|step| match (&step.search, step.state) {
                    (_, StepState::Waiting) => "Reading chats waits for your approval".to_owned(),
                    (Some(report), _)
                        if report.tested > 0
                            && report.candidates > 0
                            && step.method == "read_search"
                            && report.relevant_chats > 0
                            && reading != Reading::Caller =>
                    {
                        format!(
                            "Read raw chats: {} of {} chapters; found in at least {}",
                            report.read,
                            report.candidates,
                            counted(report.relevant_chats, "chat")
                        )
                    }
                    (Some(report), _) => format!(
                        "Read raw chats: {} of {} chapters",
                        report.read, report.candidates
                    ),
                    (None, _) => "Read raw chats".to_owned(),
                })
                .collect(),
            _ => vec!["Some of it is not recorded".to_owned()],
        };
        for label in labels {
            pieces.push(Piece {
                rung,
                label,
                chats,
                proxy,
            });
        }
    }
    if reading == Reading::Written && !steps.iter().any(|step| step.rung >= 3) {
        pieces.push(Piece {
            rung: 3,
            label: "Worded by a model from the evidence above".into(),
            chats: 0,
            proxy: false,
        });
    }
    pieces
}

/// Items the rung-3 steps read.
fn input_items(steps: &[StepResult], done: &[&StepResult]) -> usize {
    let _ = steps;
    done.iter()
        .map(|step| {
            step.items
                .iter()
                .map(|item| item.cites.len().max(1))
                .sum::<usize>()
        })
        .sum()
}

fn covered(coverage: &[FieldCoverage]) -> Option<String> {
    let annotations = coverage.iter().find(|field| field.field == "annotations")?;
    let mut line = format!(
        "Notes cover {} of {}",
        annotations.current + annotations.stale,
        counted(annotations.chats, "chat")
    );
    if annotations.stale > 0 {
        let _ = write!(line, " ({} stale)", annotations.stale);
    }
    if annotations.current + annotations.stale < annotations.chats {
        line.push_str("; shares describe the annotated chats only");
    }
    Some(line)
}

fn cost(spend: &Spend) -> Option<String> {
    if spend.requests == 0 {
        return None;
    }
    let mut line = format!(
        "{}, {} tokens",
        counted(u64::from(spend.requests), "model request"),
        thousands(spend.input_tokens + spend.output_tokens)
    );
    if let Some(cost) = spend.cost_usd {
        if cost < 0.01 {
            line.push_str(", under one cent");
        } else {
            let _ = write!(line, ", about US${cost:.2}");
        }
    }
    Some(line)
}

pub(super) fn thousands(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

pub(super) fn counted(count: u64, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{} {noun}s", thousands(count))
    }
}

fn distinct<'a>(items: impl Iterator<Item = &'a super::answer::Item>) -> u64 {
    items
        .filter_map(|item| Some((item.source_id.as_str(), item.chat_id.as_deref()?)))
        .collect::<BTreeSet<_>>()
        .len() as u64
}

/// The header as lines of text, for Mashy and agents.
pub fn text(answer: &Answer) -> String {
    let header = &answer.header;
    let mut out = format!("Interpretation: {}\n", header.interpretation);
    if let Some(saved) = &header.saved {
        let _ = writeln!(out, "Matched saved question: \"{}\"", saved.phrasing);
    }
    for piece in &header.pieces {
        let _ = writeln!(
            out,
            "- {}{}",
            piece.label,
            if piece.proxy { " (a proxy)" } else { "" }
        );
    }
    for gap in &header.not_modelled {
        let _ = writeln!(out, "Not modelled: {gap}");
    }
    for line in header
        .coverage
        .iter()
        .chain(&header.estimate)
        .chain(&header.cost)
    {
        let _ = writeln!(out, "{line}");
    }
    out
}

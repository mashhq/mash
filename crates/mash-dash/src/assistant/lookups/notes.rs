//! The lookups over what Mash derived and stored: notes a model wrote of
//! chats and their chapters, measured time, and how far notes cover a
//! period. Each runs through the question ladder's own checked lookups,
//! read-only and capped, and answers in lines that cite messages.
#[path = "ask.rs"]
mod ask;
use super::{Dash, Reader, clip, line, parse};
use mash_app::analytics::QueryScope;
use mash_app::analytics::builder::{Grain, TimeBucket};
use mash_app::core::questions::{
    self,
    answer::StepResult,
    plan::{Facet, Measure, Method},
};
use std::fmt::Write as _;

/// Notes one answer lists.
const SHOWN: usize = 60;

#[derive(serde::Deserialize)]
struct Notes {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    choice_kind: Option<String>,
    #[serde(default)]
    about: Option<String>,
    #[serde(default)]
    chat_id: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    by: Option<String>,
}

pub(super) async fn run(
    state: &Dash,
    reader: &mut Reader,
    name: &str,
    arguments: &str,
) -> Result<String, String> {
    if name == "ask" {
        return ask::run(state, reader, arguments).await;
    }
    let input: Notes = parse(arguments)?;
    let period = reader.period(
        input.from.as_deref(),
        input.to.as_deref().or(input.from.as_deref()),
    )?;
    let mut scope = QueryScope {
        start: period.after.map(|seconds| seconds * 1000),
        end: period.before.map(|seconds| seconds * 1000),
        ..QueryScope::default()
    };
    let path = state.paths.config.clone();
    let configuration =
        tokio::task::spawn_blocking(move || mash_app::config::load(path.as_deref()))
            .await
            .map_err(|_| "The lookup failed.".to_owned())?
            .map_err(|error| clip(&error.error.message, 300))?;
    if let Some(chat) = input
        .chat_id
        .as_deref()
        .filter(|chat| !chat.trim().is_empty())
    {
        // A chat named by the model is looked for on this machine.
        let source = questions::source_of(&configuration, &reader.node)
            .await
            .map_err(|error| clip(&error.error.message, 300))?
            .ok_or_else(|| "This machine's chats are not in the history database.".to_owned())?;
        scope.chats = Some(vec![mash_app::analytics::ChatRef {
            source_id: source,
            chat_id: chat.to_owned(),
        }]);
    }
    let words: Vec<String> = input
        .about
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .filter(|word| word.chars().count() >= 2)
        .take(questions::plan::MAX_WORDS)
        .map(|word| clip(word, 40).trim_end_matches('…').to_owned())
        .collect();
    let method = match name {
        "notes" => Method::Facts {
            facet: facet(input.kind.as_deref())?,
            value: input
                .choice_kind
                .filter(|_| input.kind.as_deref() == Some("choice")),
            words,
            chats_from: None,
        },
        "chapter_notes" => Method::Notes {
            note: None,
            words,
            chats_from: None,
        },
        "time" => {
            let Some(by) = input.by.as_deref() else {
                return Err("Say what to break the time down by.".to_owned());
            };
            Method::Measure(time(by)?)
        }
        _ => {
            let counts = questions::coverage(&configuration, scope)
                .await
                .map_err(|error| clip(&error.error.message, 300))?;
            return Ok(covered(&counts));
        }
    };
    let (step, coverage) = questions::look_up(&configuration, scope, zone(reader), method)
        .await
        .map_err(|error| clip(&error.error.message, 300))?;
    Ok(shown(reader, &step, &coverage))
}

fn facet(kind: Option<&str>) -> Result<Facet, String> {
    Ok(match kind {
        Some("goal") => Facet::Goal,
        Some("outcome") => Facet::Outcome,
        Some("friction") => Facet::Friction,
        Some("choice") => Facet::Choice,
        Some("topic") => Facet::Topic,
        _ => {
            return Err(
                "Say which kind of note: goal, outcome, friction, choice or topic.".to_owned(),
            );
        }
    })
}

fn time(by: &str) -> Result<Measure, String> {
    let sessions = |group_by: Vec<String>, per| Measure {
        grain: Some(Grain::Sessions),
        measures: vec![
            "sessions".into(),
            "active_minutes".into(),
            "busy_minutes".into(),
        ],
        aggregates: Vec::new(),
        group_by,
        per,
        filters: Vec::new(),
        limit: 40,
    };
    Ok(match by {
        "agent" => sessions(vec!["agent".into()], None),
        "project" => sessions(vec!["project".into()], None),
        "day" => sessions(Vec::new(), Some(TimeBucket::Day)),
        "program" => Measure {
            grain: Some(Grain::ToolCalls),
            measures: Vec::new(),
            aggregates: vec![
                questions::plan::Aggregate {
                    op: questions::plan::AggregateOp::Sum,
                    field: Some("duration_ms".into()),
                    alias: "running_ms".into(),
                },
                questions::plan::Aggregate {
                    op: questions::plan::AggregateOp::Count,
                    field: None,
                    alias: "runs".into(),
                },
            ],
            group_by: vec!["program".into()],
            per: None,
            filters: Vec::new(),
            limit: 30,
        },
        _ => return Err("Break time down by agent, project, day or program.".to_owned()),
    })
}

/// The reader's clock as an IANA zone, for whole-hour offsets; UTC else.
pub(super) fn zone(reader: &Reader) -> Option<String> {
    let seconds = reader.zone.seconds();
    if seconds == 0 || seconds % 3600 != 0 {
        return None;
    }
    // Etc zones count the other way: Etc/GMT-2 is two hours ahead.
    Some(format!("Etc/GMT{:+}", -seconds / 3600))
}

fn shown(
    reader: &mut Reader,
    step: &StepResult,
    coverage: &[mash_app::analytics::FieldCoverage],
) -> String {
    let mut out = String::new();
    for field in coverage {
        let _ = writeln!(
            out,
            "{}: {} of {} chats in this period have current notes ({} old, {} none, {} failed).",
            field.field, field.current, field.chats, field.stale, field.missing, field.failed
        );
    }
    for figure in &step.figures {
        let _ = writeln!(out, "- {}: {} {}", figure.label, figure.value, figure.unit);
    }
    if let Some(proxy) = &step.proxy {
        let _ = writeln!(out, "This stands in for: {proxy}");
    }
    for item in step.items.iter().take(SHOWN) {
        let chat = item.chat_id.as_deref().unwrap_or_default();
        if let Some(message) = &item.message_id {
            reader.saw(chat, None, message);
        }
        let _ = write!(out, "- {}", item.kind);
        if let Some(value) = &item.value {
            let _ = write!(out, " ({value})");
        }
        let _ = write!(out, " | chat_id {chat}");
        if let Some(message) = &item.message_id {
            let _ = write!(out, " | message_id {message}");
        }
        let _ = write!(out, " | {}", line(&item.text, 400));
        if let Some(quote) = &item.quote {
            let _ = write!(out, " | “{}”", line(quote, 200));
        }
        out.push('\n');
    }
    if step.items.len() > SHOWN || step.truncated {
        let _ = writeln!(
            out,
            "More notes match than are shown; narrow the period or the words."
        );
    }
    if out.is_empty() {
        out.push_str("No notes match in that period.");
    }
    out
}

fn covered(
    counts: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
) -> String {
    if counts.is_empty() {
        return "No chats in that period.".to_owned();
    }
    let mut out = String::new();
    for (field, states) in counts {
        let parts: Vec<String> = states
            .iter()
            .map(|(state, chats)| format!("{chats} {state}"))
            .collect();
        let _ = writeln!(out, "{field}: {}", parts.join(", "));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_time_breakdown_compiles_and_a_reader_zone_is_an_iana_name() {
        for by in ["agent", "project", "day", "program"] {
            let plan = questions::Plan::answering(
                "time",
                vec![questions::plan::Step {
                    id: "time".into(),
                    need: "time".into(),
                    proxy: None,
                    method: Method::Measure(time(by).unwrap()),
                }],
            );
            questions::check(plan, &QueryScope::default(), "Etc/GMT-2")
                .unwrap_or_else(|problem| panic!("{by}: {problem}"));
        }
        assert!(time("mood").is_err());
        assert!(facet(Some("vibe")).is_err());
        assert_eq!(
            zone(&Reader::new(120, "laptop".into())).as_deref(),
            Some("Etc/GMT-2")
        );
        assert_eq!(
            zone(&Reader::new(-300, "laptop".into())).as_deref(),
            Some("Etc/GMT+5")
        );
        assert_eq!(zone(&Reader::new(330, "laptop".into())), None);
    }
}

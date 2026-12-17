//! Mashy's `ask`: a question put to the question ladder with Mashy's own
//! configured model, answered in lines with the header every surface
//! shows. Reading chats is never approved from here: Mashy gets the budget
//! and tells the reader where to approve it.
use super::super::{Dash, Reader, clip, line, parse};
use mash_app::analytics::QueryScope;
use mash_app::core::questions::{self, header};
use mash_app::shared::protocol::questions::Surface;
use std::fmt::Write as _;

#[derive(serde::Deserialize)]
struct Ask {
    question: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

pub(super) async fn run(
    state: &Dash,
    reader: &mut Reader,
    arguments: &str,
) -> Result<String, String> {
    let input: Ask = parse(arguments)?;
    let period = reader.period(input.from.as_deref(), input.to.as_deref())?;
    let scope = QueryScope {
        start: period.after.map(|seconds| seconds * 1000),
        end: period.before.map(|seconds| seconds * 1000),
        exclude_subagents: true,
        ..QueryScope::default()
    };
    let Some((assistant, token, _)) = super::super::super::configured(state).await else {
        return Err("Mashy is not set up.".to_owned());
    };
    let path = state.paths.config.clone();
    let configuration =
        tokio::task::spawn_blocking(move || mash_app::config::load(path.as_deref()))
            .await
            .map_err(|_| "The lookup failed.".to_owned())?
            .map_err(|error| clip(&error.error.message, 300))?;
    let answer = questions::answer(
        &configuration,
        questions::Request {
            question: clip(&input.question, questions::MAX_QUESTION),
            nodes: None,
            scope,
            time_zone: super::zone(reader),
            plan: None,
            approved: None,
        },
        &questions::Reader::Model(crate::insights::model(&assistant, token)),
        questions::Asked {
            surface: Surface::Mashy,
            kept_at: None,
        },
    )
    .await
    .map_err(|error| clip(&error.error.message, 300))?;
    let mut out = header::text(&answer);
    for part in &answer.parts {
        let _ = write!(out, "- {}", line(&part.text, 700));
        for citation in &part.citations {
            let (Some(chat), Some(message)) = (&citation.chat_id, &citation.message_id) else {
                continue;
            };
            reader.saw(chat, None, message);
            let _ = write!(out, " | chat_id {chat} message_id {message}");
        }
        out.push('\n');
    }
    for missing in &answer.unrecorded {
        let _ = writeln!(out, "Not recorded: {missing}");
    }
    if let Some(budget) = &answer.pending {
        let _ = writeln!(
            out,
            "Answering fully needs a model to read up to {} chapters of {} candidate chats, up to {} tokens; the reader can add this question to a report to approve that.",
            budget.chapters, budget.candidate_chats, budget.max_tokens
        );
    }
    for (index, alternative) in answer.plan.alternatives.iter().enumerate() {
        let _ = writeln!(
            out,
            "Another reading {}: {}",
            index + 1,
            alternative.interpretation
        );
    }
    if !answer.plan.nearest.is_empty() {
        let _ = writeln!(out, "Nearer questions: {}", answer.plan.nearest.join("; "));
    }
    if let Some(reason) = &answer.plan.reason {
        let _ = writeln!(out, "Why not: {reason}");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mashy_questions_can_omit_dates_or_span_more_than_a_report_year() {
        let reader = Reader::new(0, "fixture".into());
        let input: Ask = parse(r#"{"question":"Did we ever discuss storage?"}"#).unwrap();
        let all = reader
            .period(input.from.as_deref(), input.to.as_deref())
            .unwrap();
        assert!(all.after.is_none() && all.before.is_none());
        let years = reader
            .period(Some("2020-01-01"), Some("2026-01-01"))
            .unwrap();
        assert!(years.before.unwrap() - years.after.unwrap() > 366 * 86_400);
    }
}

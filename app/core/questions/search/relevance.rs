//! The cheap relevance test: the configured model judges, about twenty at
//! a time, whether each candidate chapter bears on the question, from its
//! stored notes or, when it has none, the person's own lines; a yes cites
//! a line of what it was shown. One request per batch, reserved first,
//! sent once; a reply that fails Mash's checks after one correction
//! fails the step instead of treating an invalid reply as negative evidence.
use super::super::purse::{Phase, tokens};
use super::super::run::Run;
use super::pool::Chapter;
use crate::AppError;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Chapters judged per request, and characters shown of each.
pub(in crate::core::questions) const BATCH: usize = 20;
pub(in crate::core::questions) const SHOWN: usize = 600;
/// Reply tokens per request, and the instructions' share of its input.
pub(in crate::core::questions) const REPLY: u32 = 800;
pub(in crate::core::questions) const OVERHEAD: usize = 2_000;

const INSTRUCTIONS: &str = "You decide which parts of a person's past chats with coding agents bear on their question. For each numbered part, say relevant true only when its text itself bears on the question or the focus, and copy a short line from that text that shows it; otherwise relevant false and an empty line. Judge every part once.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Draft {
    verdicts: Vec<Verdict>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Verdict {
    n: u32,
    relevant: bool,
    #[schemars(length(max = 200))]
    line: String,
}

#[derive(Serialize)]
struct Shown<'a> {
    question: &'a str,
    focus: &'a str,
    parts: Vec<Part<'a>>,
}

#[derive(Serialize)]
struct Part<'a> {
    n: usize,
    text: &'a str,
}

/// The most one batch of `count` chapters can take, in tokens.
pub(in crate::core::questions) fn price(count: usize) -> u64 {
    tokens(OVERHEAD + count * SHOWN, REPLY) * 2
}

/// Which chapters of the batch pass, in order; none when the purse has no
/// room for the batch, which stops the search.
pub(super) async fn test(
    run: &mut Run<'_>,
    question: &str,
    focus: &str,
    batch: &[(&Chapter, String)],
) -> Result<Option<Vec<bool>>, AppError> {
    let Some(model) = run.model else {
        return Ok(None);
    };
    let Some(_slot) = run.model_slot().await else {
        return Ok(None);
    };
    if !run.purse.has_room(Phase::Test, price(batch.len())) {
        return Ok(None);
    }
    let shown = Shown {
        question,
        focus,
        parts: batch
            .iter()
            .enumerate()
            .map(|(n, (_, text))| Part { n: n + 1, text })
            .collect(),
    };
    let input = serde_json::to_string(&shown).map_err(|_| AppError::internal("encode a test"))?;
    let limits = crate::model::Limits {
        max_tokens: REPLY,
        timeout: std::time::Duration::from_secs(60),
        max_request: 256 * 1024,
        max_response: 256 * 1024,
    };
    let texts: Vec<&str> = batch.iter().map(|(_, text)| text.as_str()).collect();
    let written = crate::model::exchange(
        &model.endpoint(run.planning_reasons),
        limits,
        (INSTRUCTIONS, crate::model::schema::strict_for::<Draft>()),
        input,
        |draft: Draft| check(draft, &texts),
        Some(run.purse.meter(Phase::Test)),
    )
    .await;
    let written = match written {
        Ok(written) => written,
        Err(failed) if super::super::purse::unsent(&failed) => return Ok(None),
        Err(failed) => {
            run.stop_model();
            return Err(failed.error);
        }
    };
    written.outcome.map(Some).map_err(|problem| {
        run.stop_model();
        AppError::configuration(problem)
    })
}

/// One verdict per part, a yes citing a line of its text.
fn check(draft: Draft, texts: &[&str]) -> Result<Vec<bool>, String> {
    let mut verdicts = vec![None; texts.len()];
    let mut problems = Vec::new();
    for verdict in draft.verdicts {
        let Some(slot) = (verdict.n as usize)
            .checked_sub(1)
            .and_then(|at| verdicts.get_mut(at))
        else {
            problems.push(format!("part {} does not exist", verdict.n));
            continue;
        };
        let line = verdict.line.trim();
        let cited = !line.is_empty() && texts[verdict.n as usize - 1].contains(line);
        if verdict.relevant && !cited {
            problems.push(format!(
                "part {}: copy a line of its text that shows it bears on the question",
                verdict.n
            ));
        }
        *slot = Some(verdict.relevant && cited);
    }
    if let Some(missing) = verdicts.iter().position(Option::is_none) {
        problems.push(format!("part {} was not judged", missing + 1));
    }
    if problems.is_empty() {
        Ok(verdicts
            .into_iter()
            .map(|verdict| verdict.unwrap_or(false))
            .collect())
    } else {
        Err(problems.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yes_cites_a_line_it_was_shown_and_every_part_is_judged() {
        let texts = ["the release checklist ran", "lunch plans"];
        let draft = |verdicts: serde_json::Value| -> Draft {
            serde_json::from_value(serde_json::json!({"verdicts": verdicts})).unwrap()
        };
        let passed = check(
            draft(
                serde_json::json!([{"n": 1, "relevant": true, "line": "release checklist"}, {"n": 2, "relevant": false, "line": ""}]),
            ),
            &texts,
        );
        assert_eq!(passed.unwrap(), [true, false]);
        let invented = check(
            draft(
                serde_json::json!([{"n": 1, "relevant": true, "line": "tagged v2"}, {"n": 2, "relevant": false, "line": ""}]),
            ),
            &texts,
        );
        assert!(invented.unwrap_err().contains("part 1"));
        let missing = check(
            draft(serde_json::json!([{"n": 1, "relevant": false, "line": ""}])),
            &texts,
        );
        assert!(missing.unwrap_err().contains("part 2 was not judged"));
    }
}

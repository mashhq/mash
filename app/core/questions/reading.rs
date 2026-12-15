//! Rung 4's input: what a model would read of chats themselves. Each
//! chat's dialogue, the person's lines first, read through the validated
//! SQL path within the scope, masked and cut to a fixed budget; tool calls
//! and their output are never read. Its estimate names exactly what would
//! be sent, and the approval token is bound to it: a changed chat needs a
//! new approval.
use super::answer::{Estimate, Item};
use super::lookups::{blank, text};
use super::plan::Plan;
use super::run::Run;
use crate::AppError;
use crate::analytics::{ChatRef, QueryScope};
use std::collections::BTreeMap;

/// Messages of one chat read.
const MESSAGES: u32 = 400;
/// Characters of one chat sent to a model.
const CHAT_BUDGET: usize = 12_000;
/// Characters of one line: the person's, and the agent's.
const PERSON_LINE: usize = 600;
const AGENT_LINE: usize = 300;
/// Characters per token, roughly, as annotation estimates.
const CHARACTERS_PER_TOKEN: u64 = 4;
/// Reply tokens a reading is allowed.
pub(super) const REPLY_TOKENS: u32 = 6_000;
/// Instructions, schema and the other evidence, in tokens.
const OVERHEAD_TOKENS: u64 = 6_000;

/// The lines of `chats` a model would read, in each chat's order.
pub(super) async fn excerpts(run: &mut Run<'_>, chats: &[ChatRef]) -> Result<Vec<Item>, AppError> {
    let sql = super::statements::DIALOGUE;
    let mut lines = Vec::new();
    for chat in chats {
        let scope = QueryScope {
            chats: Some(vec![chat.clone()]),
            turns: None,
            ..run.scope.clone()
        };
        let result = run
            .query(sql.into(), BTreeMap::new(), Some(scope), MESSAGES)
            .await?;
        let mut rows: Vec<(bool, String, Option<String>, Option<String>)> = result
            .rows
            .iter()
            .filter_map(|row| {
                let person = text(&result, row, "role")? == "user";
                let said = text(&result, row, "dialogue_text")?;
                let most = if person { PERSON_LINE } else { AGENT_LINE };
                let said: String = said.split_whitespace().collect::<Vec<_>>().join(" ");
                Some((
                    person,
                    super::run::clip(&said, most),
                    text(&result, row, "id"),
                    text(&result, row, "created_at"),
                ))
            })
            .collect();
        let node = result
            .rows
            .first()
            .and_then(|row| text(&result, row, "node"));
        keep_within(&mut rows, CHAT_BUDGET);
        for (person, said, message_id, at) in rows {
            let item = run.item(Item {
                kind: "line".into(),
                value: Some(if person { "person" } else { "agent" }.into()),
                text: said,
                source_id: chat.source_id.clone(),
                node: node.clone(),
                chat_id: Some(chat.chat_id.clone()),
                message_id,
                at,
                ..blank()
            });
            lines.push(item);
        }
    }
    Ok(lines)
}

/// Drop lines until the chat fits its budget: the agent's from the middle
/// first, then the person's, keeping the start and the end.
fn keep_within(rows: &mut Vec<(bool, String, Option<String>, Option<String>)>, budget: usize) {
    let size = |rows: &[(bool, String, Option<String>, Option<String>)]| {
        rows.iter().map(|row| row.1.chars().count()).sum::<usize>()
    };
    for person in [false, true] {
        while size(rows) > budget {
            let middle = rows.len() / 2;
            let Some(offset) = (0..rows.len())
                .map(|distance| {
                    if distance % 2 == 0 {
                        middle + distance / 2
                    } else {
                        middle.saturating_sub(distance / 2 + 1)
                    }
                })
                .filter(|&index| index > 0 && index + 1 < rows.len())
                .find(|&index| rows[index].0 == person)
            else {
                break;
            };
            rows.remove(offset);
        }
    }
    while size(rows) > budget && !rows.is_empty() {
        rows.remove(rows.len() / 2);
    }
}

/// What reading `lines` costs, and the token that approves exactly it.
pub(super) fn estimate(
    question: &str,
    plan: &Plan,
    scope: &QueryScope,
    lines: &[Item],
    pricing: Option<crate::model::pricing::Pricing>,
) -> Estimate {
    let characters: u64 = lines
        .iter()
        .map(|line| line.text.chars().count() as u64)
        .sum();
    let input_tokens = characters / CHARACTERS_PER_TOKEN + OVERHEAD_TOKENS;
    let output_tokens = u64::from(REPLY_TOKENS);
    let mut hasher = blake3::Hasher::new();
    hasher.update(question.as_bytes());
    hasher.update(plan.digest().as_bytes());
    hasher.update(&serde_json::to_vec(scope).unwrap_or_default());
    for line in lines {
        hasher.update(line.source_id.as_bytes());
        hasher.update(line.message_id.as_deref().unwrap_or_default().as_bytes());
        hasher.update(line.text.as_bytes());
    }
    Estimate {
        chats: super::run::chats(lines).len() as u64,
        characters,
        input_tokens,
        output_tokens,
        cost_usd: pricing.map(|price| price.cost(input_tokens, output_tokens)),
        token: hasher.finalize().to_hex().to_string(),
    }
}
